//! The camera's tools in a headset as Enzo drew them (batch 1206, "Camera overlay UI overhaul"): round buttons floating over VRChat's camera
//! panel, or above a hand, each with its name under it and nothing behind them. World picture (green) and People picture (ochre), large, at
//! either end; between them the timer's arc (3, 5, 10 s and "…") and the length's ("Quality", a duration of 1, 4 or 8 s); under them the QR
//! code (purple), Left hand, Reposition, Right hand (small, grey) and Translation (blue-grey). Each is a part of its own ([`super::Zone`]),
//! so that each can follow on its own spring ([`super::super::vr`]).
//!
//! "…" opens the rest of the timer's arc: Off, and Record (a recording is not in the draft; it keeps a quiet place there rather than going).
//! While a recording runs, the arc is its Stop and clock. The desktop keeps its column of tiles ([`super::super::zones::camera_on_screen`]).

use super::{camera_record_action, count_shown, fit, look, stop_shown, Action, CameraQr, Facts, Item, Look};
use super::look::Tiles as _;
use super::super::zones::Zone;
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke};
use orbiters_core::settings::{CameraToolsOn, Photo3dLength};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_n4n0_core::menu::{PhotoMode, TIMERS};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

pub const WORLD_PICTURE: &str = mark("World picture");
pub const PEOPLE_PICTURE: &str = mark("People picture");
pub const TIMER: &str = mark("Timer");
pub const QUALITY: &str = mark("Quality");
pub const DURATION: &str = mark("duration");
pub const MORE: &str = mark("More");
pub const RECORDING: &str = mark("Recording");
/// "Record 1st person video", under its round button.
pub const FIRST_PERSON: &str = mark("1st person");
pub const LEFT_HAND: &str = mark("Left hand");
pub const RIGHT_HAND: &str = mark("Right hand");
pub const REPOSITION: &str = mark("Reposition");
pub const CENTER: &str = mark("Center");
/// All the tools moved by hand (batch 1235): under its round button where it takes Reposition's place, and in its caption.
pub const GRAB_TO_DRAG: &str = mark("Grab to drag");
/// The demo avatar's round button (batch 1209): its name under it; pointed, "Wear the demo avatar".
pub const DEMO_AVATAR: &str = mark("Demo avatar");
/// Reposition, greyed until the avatar's pattern lands ([`super::super::camera_reposition::MEASURES`]): why, in one line.
pub const REPOSITION_NEEDS_UPDATE: &str = mark("Reposition needs the next N4N0 update on your avatar.");

/// The colours by what a button does, from the draft: the world green, people ochre, the QR code purple, translation blue-grey. Fixed, not the
/// accent: the person's own accent colour must not turn World picture into People picture's colour.
pub const WORLD_TINT: Color32 = Color32::from_rgb(0x4c, 0xc0, 0x74);
pub const PEOPLE_TINT: Color32 = Color32::from_rgb(0xd8, 0xaa, 0x3e);
pub const QR_TINT: Color32 = Color32::from_rgb(0xa4, 0x6c, 0xe6);
pub const TRANSLATE_TINT: Color32 = Color32::from_rgb(0x6e, 0x94, 0xc4);
/// The kit's two buttons (batch 1209): a teal of their own, apart from the 3D pictures' green and ochre they stand beside.
pub const KIT_TINT: Color32 = Color32::from_rgb(0x3f, 0xb0, 0xb4);
/// Quick video recording (coral-red) and framing guides (cool slate-teal) in the camera cluster.
pub const VIDEO_TINT: Color32 = Color32::from_rgb(0xe0, 0x52, 0x58);
pub const FRAMING_TINT: Color32 = Color32::from_rgb(0x5a, 0xb8, 0xb8);

/// A round button of the cluster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orb {
    Picture(PhotoMode),
    Qr,
    /// The camera's Links button (batch 1215): smaller, beside the QR code's, its icon alone (pointed, the caption names it).
    Links,
    /// The tools hidden until the camera opens again (batch 1218): as small as Links, its cross alone (pointed, the caption names it).
    Close,
    Translate,
    Video,
    /// "Record 1st person video" (batch 1233).
    FirstPerson,
    /// The videos' microphone (batch 1246): small, on the upper right rim of Video's circle, its icon alone (pointed, the caption says it).
    Mic(crate::state::VideoMic),
    Framing,
    Hand(usize),
    Reposition,
    /// "Grab to drag": in Reposition's place with its name where the avatar has no N4N0 (`true`), else a small one, its icon alone.
    Drag(bool),
    /// The avatar needs a newer N4N0, small and its icon alone (pointed, the caption says what to do), where "Grab to drag" has Reposition's place.
    Update,
    /// The way back from above a hand to over the camera, in Reposition's place.
    Center,
    /// Beside the locked 3D pictures while the avatar has no capture kit (batch 1209): the demo avatar, and N4N0 added to one's own.
    Kit(super::Kit),
}

/// A chip of the timer's or the length's arc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chip {
    Timer(u32),
    /// "…": the rest of the timer's arc, open or not.
    More(bool),
    Record,
    Length(Photo3dLength),
    /// While a recording runs: its Stop and clock, across the arc.
    Rec,
}

/// The arcs' backing, with its name over it: the timer's (or More, or Recording) and the length's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arc {
    Timer,
    Length,
}

/// The lengths, as the Capture page has them.
pub const LENGTHS: [Photo3dLength; 3] = [Photo3dLength::Quick, Photo3dLength::Standard, Photo3dLength::Full];

/// The cluster's detailing (batch 1206 round 2, Enzo: "modern, simple and frictionless … do multiple prototypes and compare them"). Iterated
/// in an SVG mock at these proportions with three critics (`batch-1206/mock`), then three variants rendered side by side with his draft
/// (`orbit-camera-b1206-variant-*`, `compare.png`); [`CHOSEN`] is the one kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /// A chip's radius, in the panel's units (16: about 23 mm across, a laser's size from arm's length).
    pub chip_r: f32,
    /// The arcs' band round each chip: the same inset above, below and at both ends, by construction ([`band_mesh`]); its colour and opacity,
    /// and a hairline round it (white, this opaque) that keeps its outline over any world.
    pub inset: f32,
    pub band: Color32,
    pub band_alpha: f32,
    pub band_edge: f32,
    /// One neutral fill for every chip and small button; the chosen chip's fill and ink, and whether it is shown as a ring instead.
    pub chip: Color32,
    pub lit_chip: Color32,
    pub lit_ink: Color32,
    pub lit_ring: bool,
    /// Every name in the cluster: one size and weight (smaller only where a language's words need it, for all of them at once).
    pub label: f32,
    pub label_weight: f32,
    /// A hairline rim on each round button (white, this opaque): its edge over a world of its own colour. No halo, no drop shadow.
    pub rim: f32,
}

/// A: a light track (the band lighter than the world, as the draft's). B: a quiet dark track, the chosen chip white. C: solid, the chosen chip
/// ringed on a deep blue, larger chips and names.
pub const VARIANTS: [Detail; 3] = [
    Detail { chip_r: 16.0, inset: 4.0, band: Color32::WHITE, band_alpha: 0.10, band_edge: 0.0, chip: Color32::from_rgb(0x66, 0x6b, 0x71), lit_chip: Color32::from_rgb(0xf1, 0xf3, 0xf5), lit_ink: Color32::from_rgb(0x15, 0x19, 0x1d), lit_ring: false, label: 10.5, label_weight: weight::MEDIUM, rim: 0.10 },
    Detail { chip_r: 16.0, inset: 4.0, band: Color32::from_rgb(0x0e, 0x11, 0x14), band_alpha: 0.60, band_edge: 0.08, chip: Color32::from_rgb(0x4a, 0x50, 0x57), lit_chip: Color32::from_rgb(0xf1, 0xf3, 0xf5), lit_ink: Color32::from_rgb(0x15, 0x19, 0x1d), lit_ring: false, label: 10.5, label_weight: weight::MEDIUM, rim: 0.10 },
    Detail { chip_r: 17.0, inset: 5.0, band: Color32::from_rgb(0x0b, 0x0e, 0x11), band_alpha: 0.82, band_edge: 0.10, chip: Color32::from_rgb(0x3b, 0x41, 0x47), lit_chip: Color32::from_rgb(0x2c, 0x3a, 0x5c), lit_ink: Color32::WHITE, lit_ring: true, label: 11.5, label_weight: weight::SEMIBOLD, rim: 0.10 },
];
/// The variant kept (see [`VARIANTS`] and the report).
pub const CHOSEN: usize = 1;

thread_local! {
    /// Which variant draws: [`CHOSEN`], or another for the comparison's pictures (`screenshot`).
    static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(CHOSEN) };
}

/// The detailing drawn now.
pub fn detail() -> Detail {
    VARIANTS[DRAWN.with(|d| d.get()).min(VARIANTS.len() - 1)]
}

/// Draw with another variant on this thread (the comparison's pictures only).
pub fn draw_variant(variant: usize) {
    DRAWN.with(|d| d.set(variant));
}

/// The icons' ink, its larger side as a share of the circle's diameter: the big buttons', the small ones', a chip's (so that a QR code and a
/// mountain read the same size, which a font size did not give).
pub const ORB_INK: f32 = 0.42;
pub const SMALL_INK: f32 = 0.46;
pub const CHIP_INK: f32 = 0.36;
/// A disabled chip (the timer's without the kit): its look at this opacity. A disabled round button (Reposition until its pattern lands):
/// opaque, dimmed, its icon this grey, its name muted.
pub const OFF_ALPHA: f32 = 0.4;
pub const OFF_INK: Color32 = Color32::from_rgb(0x8a, 0x90, 0x96);
/// The arcs' names sit on a baseline this far over the band's top.
pub const TITLE_GAP: f32 = 6.0;

/// How far a name sits under its button's circle, and the room a part keeps under its circle for it.
pub const LABEL_GAP: f32 = 4.0;
pub const LABEL_ROOM: f32 = 24.0;

/// An arc's line: the circle its chips' middles lie on, and the angles (0 straight up, y down, positive to the right) of its first and last
/// chip's middle. The band runs between those two middles with semicircular ends centred on them, so that every chip has the same inset above,
/// below and at both ends (Enzo, batch 1206 round 2: the ends were "broken rounded corners", one lopsided, one cut flat).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcLine {
    pub centre: Pos2,
    pub radius: f32,
    pub from: f32,
    pub to: f32,
}

impl ArcLine {
    pub fn at(&self, angle: f32) -> Pos2 {
        pos2(self.centre.x + self.radius * angle.sin(), self.centre.y - self.radius * angle.cos())
    }

    /// `n` chips' middles at equal angular steps from the first place to the last, left to right.
    pub fn places(&self, n: usize) -> Vec<Pos2> {
        (0..n).map(|k| self.at(self.from + (self.to - self.from) * k as f32 / (n.max(2) - 1) as f32)).collect()
    }

    /// The same circle for `n` chips at the step of `of` (centred): "…" open shows three chips as far apart as the timer's four.
    pub fn centred(&self, n: usize, of: usize) -> ArcLine {
        let step = (self.to - self.from) / (of.max(2) - 1) as f32;
        let (mid, half) = ((self.from + self.to) / 2.0, step * (n.max(1) - 1) as f32 / 2.0);
        ArcLine { from: mid - half, to: mid + half, ..*self }
    }
}

/// The timer's line for `n` chips (four, or three with "…" open), at the four's step.
pub fn timer_line(w: f32, h: f32, n: usize) -> ArcLine {
    arc_line(Arc::Timer, w, h).centred(n, 4)
}

/// The line of an arc in its part `w` x `h`: the outer chips' middles `spread` either side of the middle at `outer_y`, the arch `rise` higher in
/// the middle (an arch, as drawn), on the one circle through the three.
pub fn arc_line(arc: Arc, w: f32, h: f32) -> ArcLine {
    // Both arcs' neighbouring chips 48 units apart middle to middle, a 16-unit gap (the critics: 18.5 and 14.7 read as accidental).
    let _ = w;
    let (spread, outer_y, rise) = match arc {
        Arc::Timer => (70.36_f32, h - 30.0, 14.0),
        Arc::Length => (47.33_f32, 60.0, 8.0),
    };
    let radius = (spread * spread + rise * rise) / (2.0 * rise);
    let half = (spread / radius).asin();
    ArcLine { centre: pos2(w / 2.0, outer_y - rise + radius), radius, from: -half, to: half }
}

/// The band behind an arc's chips: `half` either side of its line from the first chip's middle to the last's, with semicircular ends centred
/// on those two, as **one** mesh (a see-through stroke with two discs over its ends painted them twice, darker: the "lopsided blob"), its edge
/// anti-aliased over `feather` (a pixel, in points). Laid as cross-sections from one end's tip to the other's, each with its two edge points.
pub fn band_mesh(line: &ArcLine, half: f32, feather: f32, fill: Color32) -> egui::Mesh {
    const CAP_STEPS: usize = 14;
    let radial = |a: f32| vec2(a.sin(), -a.cos());
    let along = |a: f32| vec2(a.cos(), a.sin());
    // A cross-section of an end: `phi` from 0 at its tip to a quarter turn where it meets the band's body.
    let cap = |c: Pos2, out: egui::Vec2, side: egui::Vec2, phi: f32| {
        let (a, b) = (out * phi.cos() + side * phi.sin(), out * phi.cos() - side * phi.sin());
        [(c + a * half, a), (c + b * half, b)]
    };
    let mut sections: Vec<[(Pos2, egui::Vec2); 2]> = Vec::new();
    let quarter = std::f32::consts::FRAC_PI_2;
    for k in 0..CAP_STEPS {
        sections.push(cap(line.at(line.from), -along(line.from), radial(line.from), quarter * k as f32 / CAP_STEPS as f32));
    }
    let body = ((line.to - line.from).abs() * line.radius / 2.0).ceil().max(2.0) as usize;
    for k in 0..=body {
        let a = line.from + (line.to - line.from) * k as f32 / body as f32;
        let (m, u) = (line.at(a), radial(a));
        sections.push([(m + u * half, u), (m - u * half, -u)]);
    }
    for k in (0..CAP_STEPS).rev() {
        sections.push(cap(line.at(line.to), along(line.to), radial(line.to), quarter * k as f32 / CAP_STEPS as f32));
    }
    let mut mesh = egui::Mesh::default();
    let f = feather / 2.0;
    for [(p0, n0), (p1, n1)] in &sections {
        mesh.colored_vertex(*p0 + *n0 * f, Color32::TRANSPARENT);
        mesh.colored_vertex(*p0 - *n0 * f, fill);
        mesh.colored_vertex(*p1 - *n1 * f, fill);
        mesh.colored_vertex(*p1 + *n1 * f, Color32::TRANSPARENT);
    }
    for s in 0..sections.len() as u32 - 1 {
        let (a, b) = (4 * s, 4 * (s + 1));
        for col in 0..3 {
            mesh.add_triangle(a + col, a + col + 1, b + col + 1);
            mesh.add_triangle(a + col, b + col + 1, b + col);
        }
    }
    mesh
}

/// Where a galley's ink lies (its glyphs' own outline, not the line's height), from its top-left.
fn ink(galley: &egui::Galley) -> Rect {
    galley.rows.iter().fold(Rect::NOTHING, |r, row| r.union(row.visuals.mesh_bounds.translate(row.pos.to_vec2())))
}

/// An icon whose ink (its glyph's own outline) has `extent` for its larger side and its middle at `c` (Phosphor's glyphs differ in size and
/// sit off their line's middle), in Phosphor's fill set if asked, mirrored left to right if asked (the Left hand).
pub fn glyph(p: &Painter, c: Pos2, icon: &str, extent: f32, color: Color32, mirrored: bool, filled: bool) {
    let family = if filled { orbiters_ui::fonts::icons_fill() } else { orbiters_ui::fonts::icons() };
    let probe = ink(&p.layout_no_wrap(icon.to_owned(), egui::FontId::new(64.0, family.clone()), color));
    if !probe.is_positive() {
        return;
    }
    let galley = p.layout_no_wrap(icon.to_owned(), egui::FontId::new(64.0 * extent / probe.width().max(probe.height()), family), color);
    let inked = ink(&galley);
    let at = c - inked.center().to_vec2();
    if !mirrored {
        p.galley(at, galley, color);
        return;
    }
    // A galley's mesh holds its glyphs' places in the font atlas in texels (the tessellator divides them by the atlas's size), and may leave
    // their colour to the painter: both done here, as the tessellator would.
    let atlas = p.ctx().fonts(|f| f.font_image_size());
    let texel = vec2(1.0 / atlas[0].max(1) as f32, 1.0 / atlas[1].max(1) as f32);
    let mut mesh = egui::Mesh::default();
    for row in &galley.rows {
        let mut part = row.visuals.mesh.clone();
        part.translate(at.to_vec2() + row.pos.to_vec2());
        for v in &mut part.vertices {
            v.pos.x = 2.0 * c.x - v.pos.x;
            v.uv = (v.uv.to_vec2() * texel).to_pos2();
            if v.color == Color32::PLACEHOLDER {
                v.color = color;
            }
        }
        mesh.append(part);
    }
    p.add(Shape::mesh(mesh));
}

/// A number over its unit ("3" over "s"), the pair's ink centred at `c`.
fn stacked(p: &Painter, c: Pos2, number: &str, unit: &str, size: f32, color: Color32) {
    let top = p.layout_no_wrap(number.to_owned(), look::font(size, weight::BOLD), color);
    let under = p.layout_no_wrap(unit.to_owned(), look::font(size * 0.68, weight::MEDIUM), color);
    let (a, b) = (ink(&top), ink(&under));
    let gap = a.height() * 0.2;
    let y0 = c.y - (a.height() + gap + b.height()) / 2.0;
    p.galley(pos2(c.x - a.center().x, y0 - a.top()), top, color);
    p.galley(pos2(c.x - b.center().x, y0 + a.height() + gap - b.top()), under, color);
}

/// Words with a soft dark edge all round (no offset: a hard shadow a unit under read as doubled text), so that they read over any world with
/// nothing behind them: a bright sky too (the mock's bright-world row: a thinner edge left white names unreadable there). A crisp dark
/// outline under a unit wide (twelve copies on a ring) with a faint wider skirt: a wide blur read as a smudge on a sky (critic round 2).
fn soft_text(p: &Painter, at: Pos2, words: &str, font: egui::FontId, color: Color32, shade: bool) {
    let galley = p.layout_no_wrap(words.to_owned(), font.clone(), color);
    if shade {
        for (copies, reach, alpha) in [(12, 0.8, 0.26), (8, 1.6, 0.07)] {
            let dark = p.layout_no_wrap(words.to_owned(), font.clone(), theme::alpha(Color32::BLACK, alpha));
            for k in 0..copies {
                let a = k as f32 * std::f32::consts::TAU / copies as f32;
                p.galley(at + vec2(a.cos(), a.sin()) * reach, dark.clone(), Color32::BLACK);
            }
        }
    }
    p.galley(at, galley, color);
}

/// Where a galley's first line's baseline is, from its top.
fn baseline(galley: &egui::Galley) -> f32 {
    galley.rows.first().map_or(galley.size().y * 0.8, |row| row.pos.y + row.row.glyphs.first().map_or(row.row.size.y * 0.8, |g| g.pos.y))
}

/// Words centred on `x` with their baseline at `y`.
fn on_baseline(p: &Painter, x: f32, y: f32, words: &str, font: egui::FontId, color: Color32, shade: bool) {
    let galley = p.layout_no_wrap(words.to_owned(), font.clone(), color);
    soft_text(p, pos2(x - galley.size().x / 2.0, y - baseline(&galley)), words, font, color, shade);
}

/// The cluster's names' font: the variant's size, or smaller in a language whose names need it, the same for every name at once.
pub fn label_font(p: &Painter) -> egui::FontId {
    let d = detail();
    let names = [
        (tr(WORLD_PICTURE), Zone::CameraWorld),
        (tr(PEOPLE_PICTURE), Zone::CameraPeople),
        (tr("QR code"), Zone::CameraQr),
        (tr_ctx("translate what the camera shows", "Translate"), Zone::CameraTranslate),
        (tr("Video"), Zone::CameraVideo),
        (tr(FIRST_PERSON), Zone::CameraFirstPerson),
        (tr(super::framing_picker::FRAMING), Zone::CameraFraming),
        (tr(LEFT_HAND), Zone::CameraLeftHand),
        (tr(RIGHT_HAND), Zone::CameraRightHand),
        (tr(REPOSITION), Zone::CameraReposition),
        (tr(CENTER), Zone::CameraReposition),
    ];
    let mut size = d.label;
    while size > 9.0 && names.iter().any(|(name, zone)| p.layout_no_wrap(name.to_string(), look::font(size, d.label_weight), Color32::WHITE).size().x > zone.units().width() - 2.0) {
        size -= 0.5;
    }
    look::font(size, d.label_weight)
}

/// A name, its top `top` under its button, centred on `x`, held off the world by a soft dark edge ([`soft_text`]); smaller if this one state's
/// words need it.
fn name(p: &Painter, x: f32, top: f32, words: &str, room: f32, color: Color32) {
    let mut font = label_font(p);
    while font.size > 8.5 && p.layout_no_wrap(words.to_owned(), font.clone(), color).size().x > room {
        font.size -= 0.5;
    }
    let words = fit(p, words, &font, room);
    let wide = p.layout_no_wrap(words.clone(), font.clone(), color).size().x;
    soft_text(p, pos2(x - wide / 2.0, top), &words, font, color, true);
}

/// The timer's chips as they show now: 3, 5 and 10 s and "…"; with "…" open, Off, Record and "…" again.
fn timer_chips(facts: &Facts) -> Vec<(Chip, Action)> {
    if facts.camera.more {
        return vec![(Chip::Timer(0), Action::PictureTimerSet(0)), (Chip::Record, camera_record_action(facts)), (Chip::More(true), Action::CameraMore)];
    }
    let locked = facts.no_kit;
    TIMERS.iter().filter(|t| **t > 0).map(|t| (Chip::Timer(*t), if locked { Action::Idle } else { Action::PictureTimerSet(*t) })).chain([(Chip::More(false), Action::CameraMore)]).collect()
}

/// The parts of the cluster in a headset, or `None` where the part is not the cluster's (or this is the desktop, which keeps its tiles).
pub fn items(zone: Zone, w: f32, h: f32, facts: &Facts) -> Option<Vec<Item>> {
    if facts.desktop || !zone.in_camera_cluster() {
        return None;
    }
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
    let one = |action: Action, orb: Orb| Some(vec![Item { action, rect: whole, look: Look::CameraOrb(orb) }]);
    match zone {
        Zone::CameraPeople => one(Action::Picture(PhotoMode::People), Orb::Picture(PhotoMode::People)),
        Zone::CameraWorld => one(Action::Picture(PhotoMode::World), Orb::Picture(PhotoMode::World)),
        Zone::CameraQr => one(Action::CameraQr, Orb::Qr),
        Zone::CameraLinks => one(Action::CameraLinks, Orb::Links),
        Zone::CameraClose => one(Action::CameraDismiss, Orb::Close),
        // Today's switch (the camera's own Translate), a clean hook for what the Translation tile does (b1206/translate-vr-held).
        Zone::CameraTranslate => one(Action::Set(super::Pick::Translate(super::TranslatePick::Camera(!facts.translate.camera))), Orb::Translate),
        Zone::CameraVideo => {
            let mut out = one(if facts.camera.video_of(false) == crate::state::VideoRecState::Stopping { Action::Idle } else { Action::CameraVideo }, Orb::Video)?;
            if let Some(mic) = facts.camera.mic {
                out.push(Item { action: Action::VideoMic, rect: Rect::from_center_size(pos2(w - 17.0, 16.5), vec2(30.0, 30.0)), look: Look::CameraOrb(Orb::Mic(mic)) });
            }
            Some(out)
        }
        Zone::CameraFirstPerson => one(if facts.camera.video_of(true) == crate::state::VideoRecState::Stopping { Action::Idle } else { Action::CameraFirstPerson }, Orb::FirstPerson),
        Zone::CameraFraming => one(Action::CameraFraming, Orb::Framing),
        Zone::CameraLeftHand => one(Action::CameraToolsOn(CameraToolsOn::LeftHand), Orb::Hand(0)),
        Zone::CameraRightHand => one(Action::CameraToolsOn(CameraToolsOn::RightHand), Orb::Hand(1)),
        Zone::CameraReposition if facts.camera.tools_on == CameraToolsOn::Camera && drag_in_the_middle(facts) => one(Action::CameraDrag, Orb::Drag(true)),
        Zone::CameraReposition if facts.camera.tools_on == CameraToolsOn::Camera => one(Action::CameraReposition, Orb::Reposition),
        Zone::CameraDrag if facts.camera.tools_on == CameraToolsOn::Camera && drag_in_the_middle(facts) => one(Action::CameraReposition, Orb::Update),
        Zone::CameraDrag => one(Action::CameraDrag, Orb::Drag(false)),
        Zone::CameraReposition => one(Action::CameraToolsOn(CameraToolsOn::Camera), Orb::Center),
        Zone::CameraKitDemo => one(super::kit_demo_action(facts), Orb::Kit(super::Kit::Demo)),
        Zone::CameraKitAdd => one(Action::AddKit, Orb::Kit(super::Kit::Add)),
        Zone::CameraTimer => {
            let mut out = vec![Item { action: Action::Idle, rect: whole, look: Look::CameraArc(Arc::Timer) }];
            if stop_shown(facts) {
                let pill = Rect::from_center_size(pos2(w / 2.0, h - 40.0), vec2(w * 0.72, 34.0));
                out.push(Item { action: camera_record_action(facts), rect: pill, look: Look::CameraChip(Chip::Rec) });
                return Some(out);
            }
            let chips = timer_chips(facts);
            let places = timer_line(w, h, chips.len()).places(chips.len());
            let r = detail().chip_r;
            for ((chip, action), c) in chips.into_iter().zip(places) {
                out.push(Item { action, rect: Rect::from_center_size(c, vec2(r * 2.0 + 6.0, r * 2.0 + 6.0)), look: Look::CameraChip(chip) });
            }
            Some(out)
        }
        Zone::CameraLength => {
            let mut out = vec![Item { action: Action::Idle, rect: whole, look: Look::CameraArc(Arc::Length) }];
            let r = detail().chip_r;
            for (length, c) in LENGTHS.into_iter().zip(arc_line(Arc::Length, w, h).places(3)) {
                out.push(Item { action: Action::PictureLengthSet(length), rect: Rect::from_center_size(c, vec2(r * 2.0 + 6.0, r * 2.0 + 6.0)), look: Look::CameraChip(Chip::Length(length)) });
            }
            Some(out)
        }
        _ => None,
    }
}

/// The owner (batch 1235): where Reposition cannot work (no N4N0 on the avatar, or the eye's picture not readable), its place is "Grab to drag".
fn drag_in_the_middle(facts: &Facts) -> bool {
    use super::super::camera_reposition::{Missed, Shown};
    matches!(facts.camera.reposition, None | Some(Shown::NoMarks | Shown::Missed(Missed::NoMarks)))
}

/// Whether a part of the cluster has something to do now, in a headset: it steps away while a code's page or the friends' chooser stands over
/// the camera where it is, the arcs while a count or a flight is under way (the large count takes their place), the length where the avatar has
/// no capture kit, and the button of the hand it floats above (Center is in its place). `None`: not the cluster's, or the desktop.
pub fn needed(zone: Zone, facts: &Facts) -> Option<bool> {
    if facts.desktop || !zone.in_camera_cluster() {
        return None;
    }
    let camera = &facts.camera;
    // The links the camera read (batch 1215) take the same place.
    let links = matches!(camera.links, super::CameraLinks::Found(_));
    let covered = camera.tools_on == CameraToolsOn::Camera && (camera.web.is_some() || camera.framing_open || links || camera.share.as_ref().is_some_and(|s| s.chooser.is_some()));
    if covered {
        return Some(false);
    }
    Some(match zone {
        Zone::CameraTimer => !count_shown(facts),
        Zone::CameraLength => !count_shown(facts) && !facts.no_kit,
        // "Grab to drag" or Center where Reposition is not offered.
        Zone::CameraReposition => true,
        // Where "Grab to drag" is in the middle, this is "Update": only where an update of the avatar would bring Reposition.
        Zone::CameraDrag => camera.tools_on != CameraToolsOn::Camera || !drag_in_the_middle(facts) || camera.reposition.is_some(),
        Zone::CameraLeftHand => camera.tools_on != CameraToolsOn::LeftHand,
        Zone::CameraRightHand => camera.tools_on != CameraToolsOn::RightHand,
        Zone::CameraVideo | Zone::CameraFirstPerson => camera.can_record(),
        Zone::CameraFraming => camera.video_state == crate::state::VideoRecState::Idle,
        // Only while the avatar worn is known to have no capture kit (batch 1209).
        Zone::CameraKitDemo | Zone::CameraKitAdd => facts.no_kit,
        _ => true,
    })
}

/// What the cluster's own buttons say, pointed at (the 3D pictures, the QR code and Translation keep what they said on the tiles).
pub fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    Some(match action {
        Action::PictureTimerSet(0) => (tr("No timer").into(), tr("3D pictures start as soon as you press.").into()),
        Action::PictureTimerSet(seconds) => (
            tr!("Timer of {seconds} s", seconds = seconds),
            tr!("3D pictures start {seconds} s after you press: time to take your pose.", seconds = seconds),
        ),
        Action::PictureLengthSet(length) => (
            tr!("3D pictures of {seconds} s", seconds = super::length_seconds(length)),
            tr("Longer flies around more, and takes longer to make.").into(),
        ),
        Action::CameraMore if facts.camera.more => (tr(TIMER).into(), tr("Back to the timers.").into()),
        Action::CameraMore => (tr(MORE).into(), tr("Turn the timer off, or take a manual 3D pic.").into()),
        Action::CameraToolsOn(CameraToolsOn::LeftHand) => (tr(LEFT_HAND).into(), tr("These tools float above your left hand.").into()),
        Action::CameraToolsOn(CameraToolsOn::RightHand) => (tr(RIGHT_HAND).into(), tr("These tools float above your right hand.").into()),
        Action::CameraToolsOn(CameraToolsOn::Camera) => (tr(CENTER).into(), tr("These tools go back over VRChat's camera.").into()),
        Action::CameraDrag => (tr(GRAB_TO_DRAG).into(), tr("Hold the trigger or the grip on it and move your hand: all these tools come along. Kept for this avatar.").into()),
        _ => return None,
    })
}

/// What a press on `item` would take, by its look, for the drawing: lit, greyed.
pub fn draw(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    match item.look {
        Look::CameraOrb(orb) => draw_orb(p, item.rect, orb, facts, hovered, pressed),
        Look::CameraArc(arc) => draw_arc(p, item.rect, arc, facts),
        Look::CameraChip(chip) => draw_chip(p, item.rect, chip, facts, hovered && item.action != Action::Idle, pressed && item.action != Action::Idle),
        _ => {}
    }
}

/// A button's circle and the room under it for its name: the circle as large as the part leaves over its name.
pub fn orb_circle(rect: Rect) -> (Pos2, f32) {
    let d = rect.width().min(rect.height() - LABEL_ROOM);
    (pos2(rect.center().x, rect.top() + d / 2.0), d / 2.0)
}

/// The small ones with no name under them (pointed, the caption names them): their circle is their whole part.
fn icon_alone(orb: Orb) -> bool {
    matches!(orb, Orb::Links | Orb::Close | Orb::Drag(false) | Orb::Update | Orb::Mic(_))
}

/// A round button's circle by what it is.
fn circle_of(rect: Rect, orb: Orb) -> (Pos2, f32) {
    if icon_alone(orb) {
        return (rect.center(), rect.width().min(rect.height()) / 2.0);
    }
    let (c, r) = orb_circle(rect);
    // As wide as its part: a little smaller, so that its ring is whole.
    if matches!(orb, Orb::FirstPerson | Orb::Video) { (c, r - 1.5) } else { (c, r) }
}

/// Where a pressable item of the cluster is drawn: its middle and radius (a round button's circle, a chip's disc). The flight recorder's
/// `parts` line and hit test both measure from it.
pub fn target(item: &Item) -> Option<(Pos2, f32)> {
    painted_target(item).filter(|_| item.action != Action::Idle)
}

fn painted_target(item: &Item) -> Option<(Pos2, f32)> {
    match item.look {
        Look::CameraOrb(orb) => Some(circle_of(item.rect, orb)),
        Look::CameraChip(chip) => Some((item.rect.center(), if chip == Chip::Rec { item.rect.height() / 2.0 } else { detail().chip_r })),
        _ => None,
    }
}

/// One logical unit of hysteresis (0.7 mm at the review fixture's scale).
/// A directly hit fill always takes precedence over this rim.
const RIM: f32 = 1.0;

/// The distance outside the paint. The recording control has semicircular ends.
fn outside(item: &Item, p: Pos2) -> Option<f32> {
    let (mut c, r) = painted_target(item)?;
    if matches!(item.look, Look::CameraChip(Chip::Rec)) {
        c.x = p.x.clamp(item.rect.left() + r, item.rect.right() - r);
    }
    Some(c.distance(p) - r)
}

/// Intersect the actual band, including its rounded ends, before dividing it among the chips.
fn band_hit(zone: Zone, items: &[Item], size: egui::Vec2, p: Pos2) -> bool {
    let line = match zone {
        Zone::CameraTimer => {
            if items.iter().any(|i| matches!(i.look, Look::CameraChip(Chip::Rec))) { return false; }
            timer_line(size.x, size.y, items.iter().filter(|i| matches!(i.look, Look::CameraChip(_))).count())
        }
        Zone::CameraLength => arc_line(Arc::Length, size.x, size.y),
        _ => return false,
    };
    let angle = (p.x - line.centre.x).atan2(line.centre.y - p.y);
    line.at(angle.clamp(line.from, line.to)).distance(p) <= detail().chip_r + detail().inset
}

/// One pick per ray, independent of trigger state. Filled controls come before their rim
/// and before cells on the painted band. Within a band the caller supplies the distance
/// to the chip centre as viewed from the laser origin.
pub fn face_pick(zone: Zone, items: &[Item], size: egui::Vec2, p: Pos2, lit: Option<Action>, distance: impl Fn(Pos2) -> f32) -> Option<(usize, u8)> {
    let band = band_hit(zone, items, size, p);
    let mut best = None;
    for (i, item) in items.iter().enumerate() {
        let Some(gap) = outside(item, p) else { continue };
        let tier = if gap <= 0.0 { 0 } else if Some(item.action) == lit && gap <= RIM { 1 } else if band { 2 } else { continue };
        let (c, _) = painted_target(item)?;
        let key = (tier, distance(c));
        if best.is_none_or(|(prior, _)| key < prior) {
            best = Some((key, i));
        }
    }
    best.filter(|&(_, i)| items[i].action != Action::Idle).map(|((tier, _), i)| (i, tier))
}

/// The Reposition button's face: its icon, its words, its ring, and whether it turns.
struct RepositionFace {
    icon: &'static str,
    words: String,
    ring: Option<Color32>,
    busy: bool,
}

/// What a press did, as b1206/camera-reposition says it (its longer words in the caption under VRChat's buttons, `camera_words`).
fn reposition_face(shown: super::super::camera_reposition::Shown) -> RepositionFace {
    use super::super::camera_reposition::{Missed, Shown};
    let face = |icon: &'static str, words: &str, ring: Option<Color32>| RepositionFace { icon, words: words.into(), ring, busy: false };
    match shown {
        Shown::Measuring => RepositionFace { busy: true, ..face(icons::CROSSHAIR_SIMPLE, &tr("Repositioning…"), Some(look::accent())) },
        Shown::Done { .. } => face(icons::CHECK, &tr("Repositioned"), Some(look::accent())),
        // One or two words under a small round button; the caption under the camera says each in full and what to do (`reposition_words`).
        // The avatar's N4N0 draws no camera marks (every N4N0 before 1.0.27): what to do, not a press that cannot work.
        Shown::NoMarks | Shown::Missed(Missed::NoMarks) => face(icons::CLOUD_ARROW_UP, &tr_ctx("the camera's Reposition button: the avatar needs a newer N4N0", "Update"), Some(theme::WARN)),
        Shown::Missed(Missed::NotDrawn) => face(icons::CLOUD_ARROW_UP, &tr("Re-upload"), Some(theme::WARN)),
        Shown::Missed(Missed::NoMarksSeen) => face(icons::CLOUD_ARROW_UP, &tr("No marks"), Some(theme::WARN)),
        Shown::Missed(Missed::LocalHidden) => face(icons::USER, &tr("Local User"), Some(theme::WARN)),
        Shown::Missed(Missed::Recording) => face(icons::CROSSHAIR_SIMPLE, &tr_ctx("the camera's Reposition button: wait for the recording's end", "Wait"), None),
        Shown::Missed(Missed::Moving) => face(icons::HAND_PALM, &tr("Hold still"), Some(theme::WARN)),
        Shown::Missed(_) => face(icons::EYE, &tr("Try again"), Some(theme::WARN)),
        Shown::Idle => face(icons::CROSSHAIR_SIMPLE, &tr(REPOSITION), None),
    }
}

fn draw_orb(p: &Painter, rect: Rect, orb: Orb, facts: &Facts, hovered: bool, pressed: bool) {
    let (c, radius) = circle_of(rect, orb);
    let small = matches!(orb, Orb::Hand(_) | Orb::Reposition | Orb::Drag(_) | Orb::Update | Orb::Center | Orb::Close | Orb::Mic(_));
    // What it is, what it says, and its state: lit while what it started runs, greyed where it cannot work, dimmed while another capture runs.
    let mut ring: Option<Color32> = None;
    let mut off = false;
    let mut dim = false;
    let mut busy = false;
    let mut number: Option<(u32, u32)> = None;
    let (tint, icon, label): (Color32, &str, String) = match orb {
        Orb::Picture(mode) => {
            let mine = facts.picture_mode == Some(mode);
            let tint = if mode == PhotoMode::People { PEOPLE_TINT } else { WORLD_TINT };
            off = facts.no_kit;
            if mine && (facts.countdown.is_some() || facts.picture_flying || facts.picture_wait.is_some()) {
                ring = Some(tint);
            }
            if let Some(s) = facts.countdown.filter(|_| mine) {
                number = Some((s, facts.timer.max(s).max(1)));
            }
            busy = mine && facts.picture_flying;
            dim = !off && facts.capture_busy && !mine;
            let icon = if mode == PhotoMode::People { icons::USERS } else { icons::MOUNTAINS };
            (tint, icon, tr(if mode == PhotoMode::People { PEOPLE_PICTURE } else { WORLD_PICTURE }).into())
        }
        Orb::Qr => {
            let looking = facts.camera.qr != CameraQr::Off;
            let warn = matches!(facts.camera.qr, CameraQr::NoPicture(_));
            if looking {
                ring = Some(if warn { theme::WARN } else { QR_TINT });
            }
            let label = if facts.camera.qr_takes_a_picture() { tr("Take a picture") } else if looking { tr_ctx("stop looking for a code", "Stop") } else { tr("QR code") };
            (QR_TINT, if warn { icons::WARNING } else { icons::QR_CODE }, label.into())
        }
        Orb::Links => {
            let links = &facts.camera.links;
            if links.busy() || matches!(links, super::CameraLinks::Found(_)) {
                ring = Some(QR_TINT);
            }
            busy = links.busy();
            (QR_TINT, icons::LINK_SIMPLE, String::new())
        }
        Orb::Translate => {
            // The page's On button's stages (batch 1205), as the tile said them.
            let tile = crate::translate_words::camera_tile(&facts.translate);
            let icon = match tile.tone {
                crate::translate_words::OnTone::Busy => icons::CIRCLE_NOTCH,
                crate::translate_words::OnTone::Problem => icons::WARNING,
                _ => icons::TRANSLATE,
            };
            if facts.translate.camera {
                ring = Some(if tile.tone == crate::translate_words::OnTone::Problem { theme::WARN } else { TRANSLATE_TINT });
            }
            (TRANSLATE_TINT, icon, tile.word)
        }
        Orb::Video | Orb::FirstPerson => {
            use crate::state::VideoRecState;
            let first_person = orb == Orb::FirstPerson;
            // Dimmed while the other video records; pointed or pressed, it says so.
            dim = facts.camera.other_video(first_person).is_some();
            match facts.camera.video_of(first_person) {
                VideoRecState::Recording => {
                    ring = Some(theme::REC);
                    (theme::REC, icons::SQUARE, if facts.camera.video_mic() && !first_person {
                        format!("{} · {}", tr("Mic on"), super::clock(facts.camera.video_seconds as u32))
                    } else { super::clock(facts.camera.video_seconds as u32) })
                }
                VideoRecState::Starting => {
                    ring = Some(theme::REC);
                    (theme::REC, icons::SQUARE, if facts.camera.video_mic() { tr("Mic on") } else { tr("Starting…") }.into())
                }
                VideoRecState::Stopping => {
                    busy = true;
                    off = true;
                    (theme::REC, icons::CIRCLE_NOTCH, tr("Stopping…").into())
                }
                VideoRecState::Idle if first_person => (VIDEO_TINT, icons::VIDEO_CAMERA, tr(FIRST_PERSON).into()),
                VideoRecState::Idle => (VIDEO_TINT, icons::FILM_STRIP, tr("Video").into()),
            }
        }
        Orb::Framing => {
            if let Some(ratio) = facts.camera.framing.ratio_label() {
                ring = Some(look::accent());
                (FRAMING_TINT, icons::CROP, ratio.to_string())
            } else {
                if facts.camera.framing_open {
                    ring = Some(look::accent());
                }
                (FRAMING_TINT, icons::CROP, tr(super::framing_picker::FRAMING).into())
            }
        }
        Orb::Hand(hand) => (Color32::WHITE, icons::HAND_PALM, tr(if hand == 0 { LEFT_HAND } else { RIGHT_HAND }).into()),
        // Until the avatar's pattern (b1206/camera-patterns) lands, a press cannot measure: greyed, and pointed it says why.
        Orb::Reposition if !super::super::camera_reposition::MEASURES => {
            off = true;
            (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr(REPOSITION).into())
        }
        // What the press did, as b1206/camera-reposition says it (its longer words in the caption under VRChat's buttons, `camera_words`).
        Orb::Reposition => {
            let face = reposition_face(facts.camera.reposition.unwrap_or_default());
            (busy, ring) = (face.busy, face.ring);
            (Color32::WHITE, face.icon, face.words)
        }
        Orb::Drag(_) => {
            if facts.camera.dragging {
                ring = Some(look::accent());
            }
            (Color32::WHITE, if facts.camera.dragging { icons::HAND_GRABBING } else { icons::ARROWS_OUT_CARDINAL }, tr(GRAB_TO_DRAG).into())
        }
        Orb::Update => (Color32::WHITE, icons::CLOUD_ARROW_UP, String::new()),
        Orb::Center => (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr(CENTER).into()),
        Orb::Close => (Color32::WHITE, icons::X, String::new()),
        Orb::Mic(mic) => {
            ring = match mic {
                crate::state::VideoMic::On => Some(theme::REC),
                crate::state::VideoMic::Missing => Some(theme::WARN),
                crate::state::VideoMic::Off => None,
            };
            (Color32::WHITE, mic.icon(), String::new())
        }
        Orb::Kit(super::Kit::Demo) => {
            let (icon, label) = match &facts.camera.demo {
                Some(super::DemoSwitch::Busy) => {
                    busy = true;
                    (icons::PERSON_ARMS_SPREAD, tr("Switching avatar…"))
                }
                Some(super::DemoSwitch::Failed(_)) => (icons::ARROW_CLOCKWISE, tr("Try again")),
                Some(_) => (icons::PERSON_ARMS_SPREAD, tr(DEMO_AVATAR)),
                None => {
                    off = true;
                    (icons::PERSON_ARMS_SPREAD, tr(DEMO_AVATAR))
                }
            };
            (KIT_TINT, icon, label.into())
        }
        // Short names under the round buttons (one line in every language); pointed, the caption says them whole.
        Orb::Kit(super::Kit::Add) => (KIT_TINT, icons::N4N0_MARK, tr("Add N4N0").into()),
    };
    // Dimmed while another capture runs. A disabled one (`off`) stays opaque, its fill halfway to the band's and its icon grey: neither a hole
    // darker than the world (critic round 1) nor a pale disc over a sky (round 2).
    let fade = |col: Color32| if dim && !off { theme::alpha(col, 0.45) } else { col };
    let (hovered, pressed) = (hovered && !off, pressed && !off);
    let d = detail();
    let fill = if small {
        if pressed { theme::mix(d.chip, Color32::BLACK, 0.2) } else if hovered { theme::mix(d.chip, Color32::WHITE, 0.14) } else { d.chip }
    } else {
        theme::mix(look::tile(), tint, if pressed { 0.32 } else if hovered { 0.6 } else if ring.is_some() { 0.55 } else { 0.45 })
    };
    let fill = if off { theme::mix(fill, d.band, 0.5) } else { fill };
    p.circle_filled(c, radius, fade(fill));
    p.circle_stroke(c, radius - 0.5, Stroke::new(1.0, fade(Color32::from_white_alpha((d.rim * if off { 0.5 } else { 1.0 } * 255.0) as u8))));
    if let Some(lit) = ring {
        p.circle_stroke(c, radius - 1.5, Stroke::new(3.0, fade(lit)));
    } else if hovered {
        p.circle_stroke(c, radius - 1.0, Stroke::new(2.0, Color32::from_white_alpha(170)));
    }
    let ink = if off { OFF_INK } else { fade(Color32::WHITE) };
    match number {
        Some((s, of)) => {
            // The seconds left, and how much of the timer is left as a ring.
            super::text(p, c, Align2::CENTER_CENTER, &s.to_string(), radius * 0.78, weight::BOLD, Color32::WHITE);
            progress_ring(p, c, radius - 1.5, s as f32 / of as f32, Color32::WHITE);
        }
        // The Left hand's palm mirrored: each hand's button shows that hand, as seen from its back (the thumb toward the other hand).
        // N4N0's mark is not a Phosphor glyph: drawn as everywhere else.
        None if icon == icons::N4N0_MARK && !busy => widgets::icon(p, c, icon, radius * 2.0 * ORB_INK, ink),
        None => glyph(p, c, if busy { icons::CIRCLE_NOTCH } else { icon }, radius * 2.0 * if small { SMALL_INK } else { ORB_INK } * if orb == Orb::Qr { 0.86 } else { 1.0 }, ink, orb == Orb::Hand(0) && !busy, matches!(orb, Orb::Video | Orb::FirstPerson) && icon == icons::SQUARE && !busy),
    }
    if let Orb::Picture(_) = orb {
        three_d_badge(p, c, radius, if off { look::muted() } else { fade(Color32::WHITE) });
    }
    if off && matches!(orb, Orb::Picture(_)) {
        let at = c + vec2(radius * 0.72, -radius * 0.72);
        p.circle_filled(at, 9.0, look::tile());
        widgets::icon(p, at, icons::LOCK_SIMPLE, 11.0, look::muted());
    }
    // Its name under it: the same gap under every button, the same size for every name; a disabled one's muted, whole (it says what it is).
    if icon_alone(orb) {
        return;
    }
    name(p, c.x, c.y + radius + LABEL_GAP, &label, rect.width() - 2.0, if off { look::muted() } else if dim { theme::alpha(look::label(), 0.45) } else { look::label() });
}

/// "3D" on the two 3D pictures' buttons (batch 1218, the owner): a pill on the circle's upper left rim, where the lock is not (upper right),
/// so that what they make is told before anything is pointed at.
fn three_d_badge(p: &Painter, c: Pos2, radius: f32, ink: Color32) {
    let words = tr_ctx("badge on the camera's 3D picture buttons", "3D");
    let pill = three_d_badge_rect(c, radius);
    p.tile_filled(pill, 8.0, look::tile());
    p.tile_stroke(pill, 8.0, Stroke::new(1.0, Color32::from_white_alpha(90)), egui::StrokeKind::Inside);
    super::text(p, pill.center(), Align2::CENTER_CENTER, words, 10.0, weight::BOLD, ink);
}

/// Where [`three_d_badge`] is drawn on a 3D picture's circle (`c`, `radius`): one size in every language ("3D" is written alike in each).
fn three_d_badge_rect(c: Pos2, radius: f32) -> Rect {
    Rect::from_center_size(c + vec2(-radius * 0.72, -radius * 0.72), vec2(26.0, 16.0))
}

/// A ring from the top, clockwise, `share` of the way round.
fn progress_ring(p: &Painter, c: Pos2, radius: f32, share: f32, color: Color32) {
    let steps = 48;
    let end = (share.clamp(0.0, 1.0) * steps as f32).round() as usize;
    if end == 0 {
        return;
    }
    let points: Vec<Pos2> = (0..=end).map(|k| {
        let a = k as f32 / steps as f32 * std::f32::consts::TAU;
        c + vec2(a.sin(), -a.cos()) * radius
    }).collect();
    p.add(Shape::line(points, Stroke::new(3.0, color)));
}

fn draw_arc(p: &Painter, rect: Rect, arc_of: Arc, facts: &Facts) {
    let (w, h) = (rect.width(), rect.height());
    let d = detail();
    let line = match arc_of {
        Arc::Timer if !stop_shown(facts) => timer_line(w, h, timer_chips(facts).len()),
        _ => arc_line(arc_of, w, h),
    };
    let half = d.chip_r + d.inset;
    let feather = 1.0 / p.ctx().pixels_per_point();
    if d.band_edge > 0.0 {
        // A hairline round it: the band one unit wider, under it, seen only outside it (the band over it is see-through, so it is cut out:
        // the ring between the two outlines alone).
        let mut ring = band_ring(&line, half, half + 1.0, feather, Color32::from_white_alpha((d.band_edge * 255.0) as u8));
        ring.translate(rect.min.to_vec2());
        p.add(Shape::mesh(ring));
    }
    let mut band = band_mesh(&line, half, feather, theme::alpha(d.band, d.band_alpha));
    band.translate(rect.min.to_vec2());
    p.add(Shape::mesh(band));
    // Its name over it, muted (the buttons' names lead): Timer (More while "…" is open, Recording while one runs), or Quality with "duration"
    // under it; on baselines a fixed gap over the band's top, the same for both arcs.
    let name_of = match arc_of {
        Arc::Timer if stop_shown(facts) => tr(RECORDING),
        Arc::Timer if facts.camera.more => tr(MORE),
        Arc::Timer => tr(TIMER),
        Arc::Length => tr(QUALITY),
    };
    let band_top = rect.top() + line.centre.y - line.radius - half;
    let mut base = band_top - TITLE_GAP;
    let title = label_font(p);
    let name_of = fit(p, name_of, &title, w - 8.0);
    if arc_of == Arc::Length {
        let small = look::font(8.0, weight::MEDIUM);
        let under = fit(p, tr(DURATION), &small, w - 8.0);
        on_baseline(p, rect.center().x, base, &under, small.clone(), look::muted(), true);
        // The title's baseline over it by at least the two lines' ink with a little air (batch 1207, 400 % zoom: Japanese glyphs reach
        // further over and under their baseline, and 品質 touched 長さ at a fixed 10).
        let reach = |words: &str, font: &egui::FontId| {
            let galley = p.layout_no_wrap(words.to_owned(), font.clone(), Color32::WHITE);
            let (ink, line) = (ink(&galley), baseline(&galley));
            (line - ink.top(), ink.bottom() - line)
        };
        base -= title_step(reach(&under, &small).0, reach(&name_of, &title).1);
    }
    on_baseline(p, rect.center().x, base, &name_of, title, look::muted(), true);
    if arc_of == Arc::Length {
        // Each chip's seconds 4 units under the band right under it: they follow the arc as the chips do (one straight line left the middle
        // one twice as far off the band as the ends, the critics).
        let edge = line.radius - half;
        for (length, c) in LENGTHS.into_iter().zip(line.places(3)) {
            let chosen = facts.length == length;
            let font = look::font(d.label, if chosen { weight::SEMIBOLD } else { d.label_weight });
            let dx = c.x - line.centre.x;
            let top = rect.top() + line.centre.y - (edge * edge - dx * dx).max(0.0).sqrt() + 4.0;
            let words = format!("{} s", super::length_seconds(length));
            let wide = p.layout_no_wrap(words.clone(), font.clone(), Color32::WHITE).size().x;
            soft_text(p, pos2(rect.left() + c.x - wide / 2.0, top), &words, font, if chosen { Color32::WHITE } else { look::muted() }, true);
        }
    }
}

/// How far the Quality title's baseline sits over "duration"'s: 10 units, or more when the small line's ink over its baseline and the
/// title's under its own leave less than [`TITLE_AIR`] between them.
fn title_step(small_over: f32, title_under: f32) -> f32 {
    10.0f32.max(small_over + title_under.max(0.0) + TITLE_AIR)
}

/// The least clear space between the Quality title's ink and "duration"'s.
const TITLE_AIR: f32 = 2.0;

/// The ring between a band's outline and one `outer` wide round the same line: the band's hairline edge.
fn band_ring(line: &ArcLine, inner: f32, outer: f32, feather: f32, color: Color32) -> egui::Mesh {
    let (a, b) = (band_mesh(line, outer, feather, color), band_mesh(line, inner, 0.0, Color32::TRANSPARENT));
    // Both meshes have the same cross-sections: join each outer edge point to the inner one, either side.
    let mut mesh = egui::Mesh::default();
    let n = a.vertices.len() / 4;
    for k in 0..n {
        let (o, i) = (&a.vertices[4 * k..4 * k + 4], &b.vertices[4 * k..4 * k + 4]);
        mesh.colored_vertex(o[0].pos, Color32::TRANSPARENT);
        mesh.colored_vertex(o[1].pos, color);
        mesh.colored_vertex(i[1].pos, color);
        mesh.colored_vertex(i[2].pos, color);
        mesh.colored_vertex(o[2].pos, color);
        mesh.colored_vertex(o[3].pos, Color32::TRANSPARENT);
    }
    for k in 0..n as u32 - 1 {
        let (s, t) = (6 * k, 6 * (k + 1));
        for col in [0u32, 1, 3, 4] {
            mesh.add_triangle(s + col, s + col + 1, t + col + 1);
            mesh.add_triangle(s + col, t + col + 1, t + col);
        }
    }
    mesh
}

fn draw_chip(p: &Painter, rect: Rect, chip: Chip, facts: &Facts, hovered: bool, pressed: bool) {
    if chip == Chip::Rec {
        draw_rec(p, rect, facts, hovered, pressed);
        return;
    }
    let c = rect.center();
    // The chosen value is the one light chip (or ringed): calm, and never the accent green that would outshine World picture (the critics).
    // "…" open is not a value: its chip is the way back, an ×, unlit.
    let lit = match chip {
        Chip::Timer(t) => facts.timer == t && (t > 0 || facts.camera.more),
        Chip::Length(l) => facts.length == l,
        Chip::More(_) | Chip::Record | Chip::Rec => false,
    };
    let d = detail();
    let locked = facts.no_kit && matches!(chip, Chip::Timer(t) if t > 0);
    let base = if lit && !d.lit_ring { d.lit_chip } else if lit { d.lit_chip } else { d.chip };
    let fill = if locked { theme::alpha(d.chip, OFF_ALPHA) } else if pressed { theme::mix(base, Color32::BLACK, 0.2) } else if hovered { theme::mix(base, Color32::WHITE, 0.14) } else { base };
    let r = d.chip_r;
    p.circle_filled(c, r, fill);
    if !lit {
        p.circle_stroke(c, r - 0.5, Stroke::new(1.0, Color32::from_white_alpha((d.rim * if locked { OFF_ALPHA } else { 1.0 } * 255.0) as u8)));
    }
    if lit && d.lit_ring {
        p.circle_stroke(c, r - 1.5, Stroke::new(2.5, Color32::from_rgb(0xf1, 0xf3, 0xf5)));
    }
    if hovered {
        p.circle_stroke(c, r - 0.75, Stroke::new(1.5, Color32::from_white_alpha(190)));
    }
    let ink = if locked { theme::alpha(Color32::WHITE, OFF_ALPHA) } else if lit { d.lit_ink } else { Color32::WHITE };
    let extent = r * 2.0 * CHIP_INK;
    match chip {
        // Off as a glyph: its word does not fit a chip in every language ("Ninguno"); pointed, the caption says "No timer".
        Chip::Timer(0) => glyph(p, c, icons::PROHIBIT, extent * 1.1, ink, false, false),
        Chip::Timer(t) => stacked(p, c, &t.to_string(), "s", r * 0.8, ink),
        Chip::More(true) => glyph(p, c, icons::ARROW_LEFT, extent, ink, false, false),
        Chip::More(false) => glyph(p, c, icons::DOTS_THREE, extent * 1.45, ink, false, false),
        Chip::Record => {
            let busy = facts.capture_busy;
            p.circle_stroke(c, 8.5, Stroke::new(1.6, theme::alpha(theme::REC, if busy { 0.3 } else { 0.7 })));
            p.circle_filled(c, 5.5, if busy { theme::fg_4() } else { theme::REC });
        }
        Chip::Length(l) => {
            // 1, 4, 9: filled square, filled four, nine dots (the draft's 1, 4, 16, as one family of the same ink size).
            let (icon, filled) = match l {
                Photo3dLength::Quick => (icons::SQUARE, true),
                Photo3dLength::Standard => (icons::GRID_FOUR, true),
                Photo3dLength::Full => (icons::DOTS_NINE, false),
            };
            glyph(p, c, icon, if l == Photo3dLength::Quick { extent * 0.83 } else { extent }, ink, false, filled);
        }
        Chip::Rec => {}
    }
}

/// A recording's Stop across the timer's arc: red as recording is everywhere in Orbiters, its square, its clock and Stop; Starting… or
/// Stopping… while it does.
fn draw_rec(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let stopping = facts.rec_stopping;
    let (hovered, pressed) = (hovered && !stopping, pressed && !stopping);
    let tint = theme::REC;
    let fill = if stopping { theme::mix(look::tile(), tint, 0.25) } else if pressed { theme::mix(tint, Color32::BLACK, 0.25) } else if hovered { theme::mix(tint, Color32::WHITE, 0.1) } else { theme::mix(look::tile(), tint, 0.78) };
    let round = look::radius(rect.height() / 2.0);
    p.tile_filled(rect, round, fill);
    if hovered {
        p.tile_stroke(rect.shrink(1.0), round, Stroke::new(1.5, Color32::from_white_alpha(160)), egui::StrokeKind::Middle);
    }
    let at = pos2(rect.left() + rect.height() * 0.55, rect.center().y);
    if stopping {
        widgets::icon(p, at, icons::CIRCLE_NOTCH, 16.0, look::muted());
    } else {
        p.tile_filled(Rect::from_center_size(at, egui::Vec2::splat(11.0)), look::radius(2.0), Color32::WHITE);
    }
    let from = at.x + 12.0;
    let room = rect.right() - from - 8.0;
    let font = look::font(12.0, weight::BOLD);
    let words = if stopping {
        tr("Stopping…").to_string()
    } else if facts.rec_starting {
        tr("Starting…").to_string()
    } else {
        format!("{}  {}", super::clock(facts.recording_seconds.unwrap_or(0)), tr_ctx("stop recording", "Stop"))
    };
    p.text(pos2(from, rect.center().y), Align2::LEFT_CENTER, fit(p, &words, &font, room), font, if stopping { look::muted() } else { Color32::WHITE });
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{CameraNow, Facts};

    /// The owner's avatar the moment he installs this update: N4N0 before 1.0.27 (Toolkit 0.5.12 and older) lists its parameters to VRChat
    /// without `N4N0/Capture/Marks`. The button says "Update" (the caption: "Update N4N0 on your avatar to reposition") before any press; a press measures nothing, shows no markers, asks the
    /// avatar for nothing, and says it again; the button goes on saying it. Only VRChat's tree not having answered yet lets a press look.
    #[test]
    fn an_avatar_without_the_marks_is_told_to_update_n4n0_and_never_measured() {
        use super::super::super::camera_reposition::{self as rp, Missed, PressGate, Shown};
        use orbiters_core::osc::{capture_kit_in, capture_marks_in, OscValue, CAPTURE_PARAMETERS, MARKS_PARAMETER, PARAMETERS_PREFIX};
        let tree = |names: &[&str]| -> Vec<(String, OscValue)> {
            names.iter().map(|n| (format!("{PARAMETERS_PREFIX}{n}"), OscValue::Bool(false))).collect()
        };
        let mut old: Vec<&str> = CAPTURE_PARAMETERS.iter().copied().filter(|n| *n != MARKS_PARAMETER).collect();
        old.extend(["VelocityX", "GestureLeft"]);
        assert_eq!((capture_kit_in(&tree(&old)), capture_marks_in(&tree(&old))), (Some(true), Some(false)), "N4N0 before 1.0.27");
        assert_eq!(capture_marks_in(&tree(&CAPTURE_PARAMETERS)), Some(true), "N4N0 1.0.27");
        assert_eq!(capture_marks_in(&[("/avatar/change".to_string(), OscValue::Text("avtr_x".into()))]), None, "VRChat has not said");
        let said = capture_marks_in(&tree(&old));

        // Before any press: the button says what to do.
        let idle = rp::shown_with_marks(Shown::Idle, said);
        assert_eq!(idle, Shown::NoMarks);
        let face = reposition_face(idle);
        assert_eq!((face.icon, face.words.as_str(), face.ring, face.busy), (icons::CLOUD_ARROW_UP, &*tr_ctx("the camera's Reposition button: the avatar needs a newer N4N0", "Update"), Some(theme::WARN), false));
        // A press: refused at once, never measured, nothing asked of the avatar.
        assert_eq!(rp::press_gate(false, said, true, false), PressGate::NoMarks);
        let t0 = std::time::Instant::now();
        let mut r = rp::Reposition::default();
        r.no_marks(t0);
        assert!(!r.is_measuring() && !r.wants_marks());
        let after = rp::shown_with_marks(r.shown(t0), said);
        assert_eq!(after, Shown::Missed(Missed::NoMarks));
        assert_eq!(reposition_face(after).words, tr_ctx("the camera's Reposition button: the avatar needs a newer N4N0", "Update"));
        assert_eq!(rp::shown_with_marks(r.shown(t0 + rp::SAID_FOR), said), Shown::NoMarks, "and goes on saying it");
        // A recording running says to wait for its end first; the marks' avatar, or VRChat not having said yet, measures.
        assert_eq!(rp::press_gate(true, said, true, false), PressGate::Recording);
        assert_eq!(rp::press_gate(false, Some(true), true, false), PressGate::Measure);
        assert_eq!(rp::press_gate(false, None, true, false), PressGate::Measure);
        assert_eq!(rp::shown_with_marks(Shown::Idle, Some(true)), Shown::Idle);
        assert_eq!(rp::shown_with_marks(Shown::Idle, None), Shown::Idle);
        // The marks said, yet none ever drawn (a kit built before Toolkit 0.5.13's fix): upload again.
        assert_eq!(reposition_face(Shown::Missed(Missed::NotDrawn)).words, tr("Re-upload"));
        // With capability unknown, the short button still reports the empty look.
        let face = reposition_face(Shown::Missed(Missed::NoMarksSeen));
        assert_eq!((face.icon, face.words.as_str(), face.ring), (icons::CLOUD_ARROW_UP, &*tr("No marks"), Some(theme::WARN)));
    }

    /// Every chip of an arc, its band and the seconds under the length's chips lie inside the part, clear of the arc's name, in every variant
    /// and with "…" open; the chips at equal angular steps, mirrored about the part's middle.
    #[test]
    fn the_arcs_chips_fit_their_part() {
        for (k, d) in VARIANTS.iter().enumerate() {
            draw_variant(k);
            for (zone, arc, counts) in [(Zone::CameraTimer, Arc::Timer, vec![4, 3]), (Zone::CameraLength, Arc::Length, vec![3])] {
                let size = zone.units().size();
                let half = d.chip_r + d.inset;
                for n in counts {
                    let line = if arc == Arc::Timer { timer_line(size.x, size.y, n) } else { arc_line(arc, size.x, size.y) };
                    let chips = line.places(n);
                    for (i, c) in chips.iter().enumerate() {
                        let band = Rect::from_center_size(*c, vec2(half * 2.0, half * 2.0));
                        assert!(Rect::from_min_size(pos2(0.0, 0.0), size).shrink(1.0).contains_rect(band), "variant {k} {zone:?} chip {i} band {band:?} leaves {size:?}");
                        assert!(band.top() >= if arc == Arc::Length { 29.0 } else { 18.0 }, "variant {k} {zone:?} chip {i}'s band under its name: {band:?}");
                        for o in &chips[i + 1..] {
                            assert!(c.distance(*o) >= d.chip_r * 2.0 + 4.0, "variant {k} {zone:?} chips {i} touch");
                        }
                        let mirror = chips[n - 1 - i];
                        assert!((c.x - size.x / 2.0 + mirror.x - size.x / 2.0).abs() < 0.01 && (c.y - mirror.y).abs() < 0.01, "variant {k} {zone:?} not mirrored");
                    }
                    let steps: Vec<f32> = chips.windows(2).map(|w| w[0].distance(w[1])).collect();
                    assert!(steps.iter().all(|s| (s - 48.0).abs() < 0.05), "variant {k} {zone:?}: chips not 48 apart (a 16 gap): {steps:?}");
                    assert!(chips[0].y > chips[n / 2].y, "an arch: {chips:?}");
                }
                if arc == Arc::Length {
                    // The seconds 4 under the band under each chip, inside the part.
                    let line = arc_line(arc, size.x, size.y);
                    let edge = line.radius - half;
                    for c in line.places(3) {
                        let dx = c.x - line.centre.x;
                        let top = line.centre.y - (edge * edge - dx * dx).sqrt() + 4.0;
                        assert!(top + 14.0 <= size.y, "variant {k}: the seconds under {c:?} leave the part ({top})");
                    }
                }
            }
        }
        draw_variant(CHOSEN);
    }

    /// The band's outline, from its mesh: everywhere its edge is `half` from the arc's line between the outer chips' middles (so every chip has
    /// the same inset above, below and at both ends), and the two ends are the same.
    #[test]
    fn the_band_is_one_round_ended_stroke_of_one_width() {
        for d in VARIANTS {
            let line = arc_line(Arc::Timer, 256.0, 94.0);
            let half = d.chip_r + d.inset;
            let mesh = band_mesh(&line, half, 0.0, Color32::WHITE);
            let (a, b) = (line.at(line.from), line.at(line.to));
            for v in &mesh.vertices {
                let angle = (v.pos.x - line.centre.x).atan2(line.centre.y - v.pos.y);
                // Off the line: from its nearest point (the arc between the ends, else the nearer end's middle).
                let off = if angle >= line.from && angle <= line.to { ((v.pos - line.centre).length() - line.radius).abs() } else { v.pos.distance(a).min(v.pos.distance(b)) };
                assert!((off - half).abs() < 0.01, "{v:?} is {off} off the line, not {half}");
            }
            // One mesh, no triangle over another's inside: its area is the band's exactly (a stroke's length and two half discs).
            let area: f32 = mesh.indices.chunks(3).map(|t| {
                let [p, q, r] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].pos);
                ((q - p).x * (r - p).y - (q - p).y * (r - p).x).abs() / 2.0
            }).sum();
            let want = (line.to - line.from) * line.radius * 2.0 * half + std::f32::consts::PI * half * half;
            assert!((area - want).abs() / want < 0.01, "area {area}, a band's {want}");
        }
    }

    fn idle() -> Facts {
        Facts {
            desktop: false,
            vr_close: true,
            timer: 3,
            camera: CameraNow { kit: Some(true), reposition: Some(super::super::super::camera_reposition::Shown::Idle), ..Default::default() },
            ..Facts::default()
        }
    }

    const ZOOM: f32 = 4.0;

    /// A part as a headset shows it, at [`ZOOM`] pixels a unit: its pixels' alpha and colour.
    fn rendered(zone: Zone, facts: &Facts, draw: Option<&dyn Fn(&Painter)>) -> (usize, usize, Vec<[u8; 4]>) {
        let size = zone.units().size();
        let (w, h) = ((size.x * ZOOM).round() as u32, (size.y * ZOOM).round() as u32);
        let mut canvas = crate::overlay::Canvas::zoomed(w, h, ZOOM).in_orbit_look();
        let mut out = Vec::new();
        for _ in 0..2 {
            out = canvas.paint(0.0, |p| match draw {
                Some(draw) => draw(p),
                None => super::super::paint(p, zone, size, facts, None, None),
            }).to_vec();
        }
        (w as usize, h as usize, out.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect())
    }

    /// The band alone in its part: no pixel of it at the part's edge (the length's ends were cut flat there), mirrored about the part's middle,
    /// and from each chip's middle the band's edge is the same distance away above, below, and outward at both ends.
    #[test]
    fn the_band_s_pixels_hold_each_chip_with_one_inset() {
        for (k, d) in VARIANTS.iter().enumerate() {
            for (zone, arc, n) in [(Zone::CameraTimer, Arc::Timer, 4), (Zone::CameraTimer, Arc::Timer, 3), (Zone::CameraLength, Arc::Length, 3)] {
                let size = zone.units().size();
                let line = if arc == Arc::Timer { timer_line(size.x, size.y, n) } else { arc_line(arc, size.x, size.y) };
                let half = d.chip_r + d.inset;
                let draw = |p: &Painter| {
                    p.add(Shape::mesh(band_mesh(&line, half, 1.0 / p.ctx().pixels_per_point(), Color32::WHITE)));
                };
                let (w, h, px) = rendered(zone, &Facts::default(), Some(&draw));
                let a = |x: usize, y: usize| px[y * w + x][3] as f32 / 255.0;
                for x in 0..w {
                    assert!(a(x, 0) == 0.0 && a(x, h - 1) == 0.0, "variant {k} {zone:?}: the band reaches the part's edge");
                }
                for y in 0..h {
                    assert!(a(0, y) == 0.0 && a(w - 1, y) == 0.0, "variant {k} {zone:?}: the band reaches the part's side");
                    for x in 0..w / 2 {
                        assert!((a(x, y) - a(w - 1 - x, y)).abs() < 0.08, "variant {k} {zone:?}: not mirrored at ({x}, {y})");
                    }
                }
                // From a chip's middle along `dir`, where the band's alpha falls under a half: in units.
                let reach = |c: Pos2, dir: egui::Vec2| {
                    let mut t = 0.0;
                    loop {
                        let q = (c + dir * t) * ZOOM;
                        let (x, y) = (q.x.round() as isize, q.y.round() as isize);
                        if x < 0 || y < 0 || x >= w as isize || y >= h as isize || a(x as usize, y as usize) < 0.5 {
                            return t;
                        }
                        t += 0.05;
                    }
                };
                let chips = line.places(n);
                let mut insets = Vec::new();
                for (i, c) in chips.iter().enumerate() {
                    let angle = (c.x - line.centre.x).atan2(line.centre.y - c.y);
                    let radial = vec2(angle.sin(), -angle.cos());
                    insets.push(reach(*c, radial) - d.chip_r);
                    insets.push(reach(*c, -radial) - d.chip_r);
                    if i == 0 || i == n - 1 {
                        let out = if i == 0 { -vec2(angle.cos(), angle.sin()) } else { vec2(angle.cos(), angle.sin()) };
                        for turn in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
                            let dir = (out * turn.cos() + radial * turn.sin()).normalized();
                            insets.push(reach(*c, dir) - d.chip_r);
                        }
                    }
                }
                assert!(insets.iter().all(|i| (i - d.inset).abs() < 0.4), "variant {k} {zone:?} {n} chips: insets {insets:?}, not {}", d.inset);
            }
        }
    }

    /// Where a round button's circle is in its part's pixels (by its fill, above its name) and where its name's ink begins, in units.
    fn measured(zone: Zone, facts: &Facts) -> (Pos2, f32, f32, Rect, Vec<bool>, usize) {
        let (w, h, px) = rendered(zone, facts, None);
        let (c, radius) = orb_circle(Rect::from_min_size(pos2(0.0, 0.0), zone.units().size()));
        let foot = ((c.y + radius + 1.0) * ZOOM) as usize;
        // A disabled button is drawn at [`OFF_ALPHA`]: its circle is found by a lower alpha (the names' soft edge is dark, and they are found
        // by their light ink).
        let solid = |x: usize, y: usize| px[y * w + x][3] > 80;
        let (mut lo, mut hi) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
        for y in 0..foot.min(h) {
            for x in 0..w {
                if solid(x, y) {
                    lo = lo.min(pos2(x as f32, y as f32));
                    hi = hi.max(pos2(x as f32 + 1.0, y as f32 + 1.0));
                }
            }
        }
        let circle = Rect::from_min_max(lo, hi);
        let name_top = (foot..h).find(|y| (0..w).any(|x| px[y * w + x][3] > 200 && px[y * w + x][0] > 120)).unwrap_or(h) as f32 / ZOOM;
        // The "3D" on the 3D pictures is not their icon: measured on its own ([`the_3d_pictures_say_3d`]).
        let badge = matches!(zone, Zone::CameraWorld | Zone::CameraPeople).then(|| three_d_badge_rect(c, radius).expand(1.0));
        let in_badge = |x: usize, y: usize| badge.is_some_and(|b| b.contains(pos2((x as f32 + 0.5) / ZOOM, (y as f32 + 0.5) / ZOOM)));
        // The icon's ink: bright pixels inside the circle.
        let mut ink_lo = pos2(f32::MAX, f32::MAX);
        let mut ink_hi = pos2(f32::MIN, f32::MIN);
        let mut mask = vec![false; w * h];
        for y in 0..foot.min(h) {
            for x in 0..w {
                let q = px[y * w + x];
                let inside = (pos2(x as f32 + 0.5, y as f32 + 0.5) - circle.center()).length() < circle.width() / 2.0 - 2.0 * ZOOM;
                if inside && !in_badge(x, y) && q[0] > 215 && q[1] > 215 && q[2] > 215 {
                    mask[y * w + x] = true;
                    ink_lo = ink_lo.min(pos2(x as f32, y as f32));
                    ink_hi = ink_hi.max(pos2(x as f32 + 1.0, y as f32 + 1.0));
                }
            }
        }
        let scale = |r: Rect| Rect::from_min_max(r.min / ZOOM, r.max / ZOOM);
        (scale(circle).center(), circle.width() / ZOOM / 2.0, name_top, scale(Rect::from_min_max(ink_lo, ink_hi)), mask, w)
    }

    /// The cluster measured in its pixels (Enzo, batch 1206 round 2: "broken rounded corners, weird spacings on the edges, the left hand button
    /// icon represents a right hand"): each pair of buttons mirrored about the middle, level, their names at one height; the second row's
    /// QR code, hands and Translation on one baseline and Reposition over them (the middle three's keystone); one gap under every circle;
    /// each icon's ink in its circle's middle; the Left hand's palm the Right hand's mirrored.
    #[test]
    fn the_cluster_measures_symmetric_in_its_pixels() {
        let facts = idle();
        let at = |zone: Zone| zone.units();
        let mut seen = std::collections::HashMap::new();
        for zone in [Zone::CameraWorld, Zone::CameraPeople, Zone::CameraQr, Zone::CameraTranslate, Zone::CameraLeftHand, Zone::CameraRightHand, Zone::CameraReposition] {
            seen.insert(zone, measured(zone, &facts));
        }
        let middle = |zone: Zone| at(zone).min.to_vec2() + seen[&zone].0.to_vec2();
        for (l, r) in [(Zone::CameraWorld, Zone::CameraPeople), (Zone::CameraQr, Zone::CameraTranslate), (Zone::CameraLeftHand, Zone::CameraRightHand)] {
            let (a, b) = (middle(l), middle(r));
            assert!((a.x + b.x).abs() < 0.3, "{l:?} at {a:?} and {r:?} at {b:?} not mirrored about the middle");
            assert!((a.y - b.y).abs() < 0.3, "{l:?} and {r:?} not level");
            assert!((seen[&l].1 - seen[&r].1).abs() < 0.3, "{l:?} and {r:?} not one size");
            let (na, nb) = (at(l).min.y + seen[&l].2, at(r).min.y + seen[&r].2);
            assert!((na - nb).abs() < 0.3, "{l:?}'s name at {na}, {r:?}'s at {nb}");
        }
        let name = |zone: Zone| at(zone).min.y + seen[&zone].2;
        assert!((name(Zone::CameraLeftHand) - name(Zone::CameraQr)).abs() < 0.3, "the hands' names at {}, the QR code's at {}", name(Zone::CameraLeftHand), name(Zone::CameraQr));
        assert!(name(Zone::CameraReposition) < name(Zone::CameraLeftHand) - 10.0, "Reposition over the row");
        assert!(middle(Zone::CameraReposition).x.abs() < 0.3, "Reposition off the middle: {:?}", middle(Zone::CameraReposition));
        // One gap under every circle.
        let gaps: Vec<f32> = seen.values().map(|(c, r, top, ..)| top - (c.y + r)).collect();
        assert!(gaps.iter().all(|g| (g - gaps[0]).abs() < 0.5), "gaps under the circles {gaps:?}");
        // Icons in their circles' middles (a quarter unit: a pixel at 4 a unit).
        // (Reposition is disabled until its pattern lands: its icon is drawn faint, measured in the next test.)
        for (zone, (c, _, _, ink, ..)) in seen.iter().filter(|(zone, _)| **zone != Zone::CameraReposition || camera_reposition_measures()) {
            assert!(ink.is_positive() && (ink.center() - *c).length() < 0.5, "{zone:?}'s icon at {:?}, its circle at {c:?}", ink.center());
        }
        // The hands mirrored: the Left hand's ink, flipped, on the Right hand's.
        let (l, r) = (&seen[&Zone::CameraLeftHand], &seen[&Zone::CameraRightHand]);
        let (w, lm, rm) = (l.5, &l.4, &r.4);
        // Circle middles in pixels (not truncated: a pixel off halves a thin stroke's overlap); a pixel's middle is at x + 0.5.
        let (cl, cr) = (l.0.x * ZOOM, r.0.x * ZOOM);
        // The shape alone: the best of a two-pixel slide either way (where each icon sits in its circle is the test above).
        let (both, either) = (-2..=2isize)
            .map(|slide| {
                let (mut both, mut either) = (0, 0);
                for (i, on) in lm.iter().enumerate() {
                    let (x, y) = ((i % w) as isize, i / w);
                    let flipped = (cr + (cl - (x as f32 + 0.5)) - 0.5).round() as isize + slide;
                    let other = flipped >= 0 && (flipped as usize) < w && rm[y * w + flipped as usize];
                    both += (*on && other) as usize;
                    either += (*on || other) as usize;
                }
                (both, either)
            })
            .max_by(|a, b| (a.0 as f32 / a.1.max(1) as f32).total_cmp(&(b.0 as f32 / b.1.max(1) as f32)))
            .unwrap();
        assert!(either > 0 && both as f32 / either as f32 > 0.8, "the Left hand's palm is not the Right hand's mirrored: {both} of {either}");
        let unflipped = lm.iter().zip(rm.iter()).filter(|(a, b)| **a && **b).count();
        assert!((unflipped as f32) < both as f32 * 0.9, "the two hands drawn alike");
    }

    /// Batch 1218, the owner: "3D" on the World and People pictures' buttons. Each has it at the same place on its circle (upper left, the
    /// lock's opposite), written in light ink on its own dark pill, inside the circle's bounds and over neither its icon nor its name.
    #[test]
    fn the_3d_pictures_say_3d() {
        for facts in [idle(), Facts { no_kit: true, ..idle() }] {
            let mut places = Vec::new();
            for zone in [Zone::CameraWorld, Zone::CameraPeople] {
                let (w, h, px) = rendered(zone, &facts, None);
                let (c, radius) = orb_circle(Rect::from_min_size(pos2(0.0, 0.0), zone.units().size()));
                let badge = three_d_badge_rect(c, radius);
                let (icon, name_top) = { let m = measured(zone, &facts); (m.3, m.2) };
                assert!(!badge.intersects(icon), "{zone:?}: the badge {badge:?} on the icon {icon:?}");
                assert!(badge.bottom() < name_top && badge.left() >= c.x - radius && badge.top() >= c.y - radius, "{zone:?}: the badge {badge:?} out of its circle");
                let (mut light, mut dark) = (0, 0);
                for y in (badge.top() * ZOOM) as usize..((badge.bottom() * ZOOM) as usize).min(h) {
                    for x in (badge.left() * ZOOM) as usize..((badge.right() * ZOOM) as usize).min(w) {
                        let q = px[y * w + x];
                        if q[3] > 200 && q[0] > 120 && q[1] > 120 && q[2] > 120 { light += 1 } else if q[3] > 200 && q[0] < 90 { dark += 1 }
                    }
                }
                assert!(light > 40 && dark > light, "{zone:?} no_kit {}: {light} light and {dark} dark pixels in its badge", facts.no_kit);
                places.push(badge.min - c);
            }
            assert!((places[0] - places[1]).length() < 0.01, "the badges at {places:?} from their circles");
        }
    }

    fn camera_reposition_measures() -> bool {
        super::super::super::camera_reposition::MEASURES
    }

    /// The arc and its round caps are pressable across their painted width.
    #[test]
    fn each_arc_chip_owns_its_cell_of_the_band() {
        let d = detail();
        for zone in [Zone::CameraTimer, Zone::CameraLength] {
            let size = zone.units().size();
            let items = items(zone, size.x, size.y, &idle()).unwrap();
            let pick = |p| face_pick(zone, &items, size, p, None, |c| c.distance(p));
            let chips: Vec<(usize, Pos2)> = items.iter().enumerate().filter(|(_, it)| matches!(it.look, Look::CameraChip(_)) && it.action != Action::Idle).map(|(i, it)| (i, it.rect.center())).collect();
            assert!(chips.len() >= 3, "{zone:?}: {} chips", chips.len());
            let line = arc_line(if zone == Zone::CameraTimer { Arc::Timer } else { Arc::Length }, size.x, size.y);
            let angle = |q: Pos2| (q.x - line.centre.x).atan2(line.centre.y - q.y);
            let at = |a: f32, along: f32| pos2(line.centre.x + along * a.sin(), line.centre.y - along * a.cos());
            let radius = line.centre.distance(chips[0].1);
            let reach = d.chip_r + d.inset;
            for (k, &(i, c)) in chips.iter().enumerate() {
                let a = angle(c);
                let step = if k + 1 < chips.len() { angle(chips[k + 1].1) - a } else { a - angle(chips[k - 1].1) };
                assert_eq!(pick(c).map(|h| h.0), Some(i), "{zone:?} chip {k} at its middle");
                // Just inside its cell's borders, at the band's inner and outer edge with the margin: still this chip.
                for da in [-0.49 * step, 0.49 * step] {
                    for dr in [-(reach - 0.5), 0.0, reach - 0.5] {
                        let p = at(a + da, radius + dr);
                        let expected = (a + da >= line.from && a + da <= line.to || c.distance(p) <= reach).then_some(i);
                        assert_eq!(pick(p).map(|h| h.0), expected, "{zone:?} chip {k}: {p:?} (da {da:.3}, dr {dr})");
                    }
                }
                // Past the margin off the band, on this chip's angle: nothing of this part.
                for dr in [-(reach + 1.0), reach + 1.0] {
                    assert_eq!(pick(at(a, radius + dr)), None, "{zone:?} chip {k} {dr} off the band");
                }
            }
            // Past the ends, beyond half a step: nothing.
            let (first, last) = (angle(chips[0].1), angle(chips[chips.len() - 1].1));
            let step = angle(chips[1].1) - first;
            assert_eq!(pick(at(first - 0.6 * step, radius)), None);
            assert_eq!(pick(at(last + 0.6 * step, radius)), None);
            // The band is tier 2; direct hits on a filled chip are tier 0.
            assert!(pick(at(first + 0.45 * step, radius)).unwrap().1 == 2);
            assert!(pick(chips[0].1).unwrap().1 == 0);
        }
    }

    /// A lit round button can keep the one-unit rim around its fill.
    #[test]
    fn round_buttons_only_hold_a_one_unit_rim() {
        for zone in [Zone::CameraWorld, Zone::CameraPeople, Zone::CameraQr, Zone::CameraTranslate, Zone::CameraLeftHand, Zone::CameraRightHand, Zone::CameraReposition] {
            let size = zone.units().size();
            let items = items(zone, size.x, size.y, &idle()).unwrap();
            let pick = |p| face_pick(zone, &items, size, p, None, |c| c.distance(p));
            let (i, (c, r)) = items.iter().enumerate().find_map(|(i, it)| matches!(it.look, Look::CameraOrb(_)).then(|| (i, target(it).unwrap()))).unwrap();
            for dir in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0), vec2(0.6, 0.8)] {
                let p = c + dir * (r + 0.5);
                let near = face_pick(zone, &items, size, p, Some(items[i].action), |c| c.distance(p));
                assert_eq!(pick(p), None);
                assert_eq!(near.map(|h| h.0), Some(i), "{zone:?} {dir:?} within its reach");
                assert!(near.unwrap().1 == 1, "the held rim is tier 1");
                assert_eq!(pick(c + dir * (r + RIM + 1.0)), None, "{zone:?} {dir:?} past its reach");
            }
            assert!(pick(c).unwrap().1 == 0);
        }
    }

    /// A disabled Reposition reads as one: its circle opaque and dimmer than the working hands' (neither a hole nor a pale disc), its icon
    /// grey, its name drawn.
    #[test]
    fn a_disabled_reposition_reads_faint_not_sunk() {
        if camera_reposition_measures() {
            return;
        }
        let zone = Zone::CameraReposition;
        let (w, h, px) = rendered(zone, &idle(), None);
        let (c, radius) = orb_circle(Rect::from_min_size(pos2(0.0, 0.0), zone.units().size()));
        let q = px[(c.y * ZOOM) as usize * w + ((c.x - radius * 0.7) * ZOOM) as usize];
        assert!(q[3] == 255, "its fill see-through: alpha {}", q[3]);
        let (hw, _, hand) = rendered(Zone::CameraLeftHand, &idle(), None);
        let (hc, hr) = orb_circle(Rect::from_min_size(pos2(0.0, 0.0), Zone::CameraLeftHand.units().size()));
        let o = hand[(hc.y * ZOOM) as usize * hw + ((hc.x - hr * 0.7) * ZOOM) as usize];
        let light = |q: [u8; 4]| q[0] as u32 + q[1] as u32 + q[2] as u32;
        assert!(light(q) < light(o), "disabled {q:?} not dimmer than a working hand {o:?}");
        let white = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| (pos2(*x as f32 + 0.5, *y as f32 + 0.5) / ZOOM - c).length() < radius - 2.0).any(|(x, y)| px[y * w + x][..3].iter().all(|v| *v > 215));
        assert!(!white, "its icon drawn white");
        let named = (((c.y + radius) * ZOOM) as usize..h).any(|y| (0..w).any(|x| px[y * w + x][3] > 200 && px[y * w + x][0] > 120));
        assert!(named, "its name drawn whole");
    }

    /// The timer's numbers over their "s", the pair's ink in the chip's middle.
    #[test]
    fn the_timer_s_numbers_sit_in_their_chips_middles() {
        let facts = Facts { timer: 0, ..idle() };
        let zone = Zone::CameraTimer;
        let (w, h, px) = rendered(zone, &facts, None);
        let size = zone.units().size();
        for c in arc_line(Arc::Timer, size.x, size.y).places(4).into_iter().take(3) {
            let r = detail().chip_r - 1.0;
            let (mut lo, mut hi) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
            for y in 0..h {
                for x in 0..w {
                    let q = px[y * w + x];
                    let at = pos2(x as f32 + 0.5, y as f32 + 0.5) / ZOOM;
                    if (at - c).length() < r && q[0] > 215 && q[1] > 215 && q[2] > 215 {
                        lo = lo.min(at);
                        hi = hi.max(at);
                    }
                }
            }
            let ink = Rect::from_min_max(lo, hi);
            assert!(ink.is_positive() && (ink.center() - c).length() < 0.6, "a timer's words at {:?}, its chip at {c:?}", ink.center());
        }
    }

    /// A chip pointed at keeps the laser just past its cell, never over another chip's own circle, and a part never pointed at gains nothing.
    #[test]
    fn a_pointed_part_keeps_the_laser_a_little_past_its_cell() {
        let facts = idle();
        let zone = Zone::CameraTimer;
        let size = zone.units().size();
        let items = items(zone, size.x, size.y, &facts).expect("the timer's chips");
        let chips: Vec<(usize, Pos2, f32)> = items.iter().enumerate().filter(|(_, it)| matches!(it.look, Look::CameraChip(_))).filter_map(|(i, it)| target(it).map(|(c, r)| (i, c, r))).collect();
        let line = arc_line(Arc::Timer, size.x, size.y);
        for &(i, c, r) in &chips {
            let out = (c - line.centre).normalized();
            for gap in [0.5, 1.5, detail().inset + 2.0, r * 2.4] {
                let p = c + out * (r + gap);
                let pick = |lit| face_pick(zone, &items, size, p, lit, |q| q.distance(p));
                if gap <= RIM {
                    assert_eq!(pick(Some(items[i].action)), Some((i, 1)));
                    assert_eq!(pick(None), Some((i, 2)));
                } else if gap <= detail().inset {
                    assert_eq!(pick(Some(items[i].action)), Some((i, 2)));
                } else {
                    assert_eq!(pick(Some(items[i].action)), None);
                    assert_eq!(pick(None), None);
                }
            }
        }
        for pair in chips.windows(2) {
            let ((a, _, _), (b, cb, _)) = (pair[0], pair[1]);
            assert_eq!(face_pick(zone, &items, size, cb, Some(items[a].action), |q| q.distance(cb)), Some((b, 0)));
        }
    }

    #[test]
    fn across_parts_the_painted_one_then_the_lit_one_wins() {
        let zone = Zone::CameraTimer;
        let size = zone.units().size();
        let items = items(zone, size.x, size.y, &idle()).unwrap();
        let (idx, c, r) = items.iter().enumerate().find_map(|(i, it)| target(it).map(|(c,r)| (i,c,r))).unwrap();
        let lit = Some(items[idx].action);
        for (p, expected) in [(c, Some((idx, 0))), (c - vec2(0., 6. * r), None), (pos2(0.5, 0.5), None)] {
            assert_eq!(face_pick(zone, &items, size, p, lit, |q| q.distance(p)), expected);
        }
    }

    #[test]
    fn a_press_takes_the_chip_shown_lit_this_frame() {
        let zone = Zone::CameraTimer;
        let size = zone.units().size();
        let items = items(zone, size.x, size.y, &idle()).unwrap();
        let chips: Vec<_> = items.iter().enumerate().filter_map(|(i, it)| target(it).map(|(c,r)| (i,c,r))).collect();
        for pair in chips.windows(2) {
            let ((a, ca, r), (b, cb, _)) = (pair[0], pair[1]);
            for p in [cb, ca + (cb-ca).normalized() * (4. * r - 1.), ca + (cb-ca).normalized() * (4. * r + 1.)] {
                let pick = |lit| face_pick(zone, &items, size, p, lit, |q| q.distance(p));
                assert_eq!(pick(Some(items[a].action)), pick(None));
                if p == cb { assert_eq!(pick(None), Some((b, 0))); }
            }
        }
    }

    /// Quality over "duration" in every language with clear air between their ink (batch 1207, 400 % zoom: 品質 touched 長さ): between the
    /// title's top and "duration"'s baseline a run of rows with no light pixel at least [`TITLE_AIR`] less a unit of edge softness high.
    #[test]
    fn the_quality_title_clears_its_duration_in_every_language() {
        assert_eq!(title_step(6.0, 2.0), 10.0, "a short Latin pair keeps its 10 units");
        let zone = Zone::CameraLength;
        let size = zone.units().size();
        let line = arc_line(Arc::Length, size.x, size.y);
        let duration_base = line.centre.y - line.radius - detail().chip_r - detail().inset - TITLE_GAP;
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let (w, _, px) = rendered(zone, &idle(), None);
                let lit = |y: usize| (0..w).any(|x| {
                    let q = px[y * w + x];
                    q[3] > 100 && q[0].max(q[1]).max(q[2]) > 90
                });
                let bottom = ((duration_base - 3.0) * ZOOM) as usize;
                let top = (0..bottom).find(|&y| lit(y)).expect("a title over the band");
                // Past the title's first unit (an i's dot or an accent stands clear of its letters).
                let (mut run, mut best) = (0, 0);
                for y in top + ZOOM as usize..bottom {
                    run = if lit(y) { 0 } else { run + 1 };
                    best = best.max(run);
                }
                let air = best as f32 / ZOOM;
                assert!(air >= TITLE_AIR - 1.0, "{language:?}: {air} units clear between Quality and its duration");
            });
        }
    }
}
