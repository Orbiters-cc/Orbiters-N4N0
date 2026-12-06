//! The camera's tools in a headset as Enzo drew them (batch 1206, "Camera overlay UI overhaul"): round buttons floating over VRChat's camera
//! panel, or above a hand, each with its name under it and nothing behind them. World picture (green) and People picture (ochre), large, at
//! either end; between them the timer's arc (3, 5, 10 s and "…") and the length's ("Quality", a duration of 1, 4 or 8 s); under them the QR
//! code (purple), Left hand, Reposition, Right hand (small, grey) and Translation (blue-grey). Each is a part of its own ([`super::Zone`]),
//! so that each can follow on its own spring ([`super::super::vr`]).
//!
//! "…" opens the rest of the timer's arc: Off, and Record (a recording is not in the draft; it keeps a quiet place there rather than going).
//! While a recording runs, the arc is its Stop and clock. The desktop keeps its column of tiles ([`super::super::zones::camera_on_screen`]).

use super::{camera_record_action, count_shown, fit, look, stop_shown, Action, CameraQr, Facts, Item, Look};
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
pub const LEFT_HAND: &str = mark("Left hand");
pub const RIGHT_HAND: &str = mark("Right hand");
pub const REPOSITION: &str = mark("Reposition");
pub const CENTER: &str = mark("Center");
/// Reposition, greyed until the avatar's pattern lands ([`super::super::camera_reposition::MEASURES`]): why, in one line.
pub const REPOSITION_NEEDS_UPDATE: &str = mark("Reposition needs the next N4N0 update on your avatar.");

/// The colours by what a button does, from the draft: the world green, people ochre, the QR code purple, translation blue-grey. Fixed, not the
/// accent: the person's own accent colour must not turn World picture into People picture's colour.
pub const WORLD_TINT: Color32 = Color32::from_rgb(0x4c, 0xc0, 0x74);
pub const PEOPLE_TINT: Color32 = Color32::from_rgb(0xd8, 0xaa, 0x3e);
pub const QR_TINT: Color32 = Color32::from_rgb(0xa4, 0x6c, 0xe6);
pub const TRANSLATE_TINT: Color32 = Color32::from_rgb(0x6e, 0x94, 0xc4);

/// A round button of the cluster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orb {
    Picture(PhotoMode),
    Qr,
    Translate,
    Hand(usize),
    Reposition,
    /// The way back from above a hand to over the camera, in Reposition's place.
    Center,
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
        // Today's switch (the camera's own Translate), a clean hook for what the Translation tile does (b1206/translate-vr-held).
        Zone::CameraTranslate => one(Action::Set(super::Pick::Translate(super::TranslatePick::Camera(!facts.translate.camera))), Orb::Translate),
        Zone::CameraLeftHand => one(Action::CameraToolsOn(CameraToolsOn::LeftHand), Orb::Hand(0)),
        Zone::CameraRightHand => one(Action::CameraToolsOn(CameraToolsOn::RightHand), Orb::Hand(1)),
        Zone::CameraReposition if facts.camera.tools_on == CameraToolsOn::Camera => one(Action::CameraReposition, Orb::Reposition),
        Zone::CameraReposition => one(Action::CameraToolsOn(CameraToolsOn::Camera), Orb::Center),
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

/// Whether a part of the cluster has something to do now, in a headset: it steps away while a code's page or the friends' chooser stands over
/// the camera where it is, the arcs while a count or a flight is under way (the large count takes their place), the length where the avatar has
/// no capture kit, and the button of the hand it floats above (Center is in its place). `None`: not the cluster's, or the desktop.
pub fn needed(zone: Zone, facts: &Facts) -> Option<bool> {
    if facts.desktop || !zone.in_camera_cluster() {
        return None;
    }
    let camera = &facts.camera;
    let covered = camera.tools_on == CameraToolsOn::Camera && (camera.web.is_some() || camera.share.as_ref().is_some_and(|s| s.chooser.is_some()));
    if covered {
        return Some(false);
    }
    Some(match zone {
        Zone::CameraTimer => !count_shown(facts),
        Zone::CameraLength => !count_shown(facts) && !facts.no_kit,
        Zone::CameraReposition => camera.tools_on != CameraToolsOn::Camera || camera.reposition.is_some(),
        Zone::CameraLeftHand => camera.tools_on != CameraToolsOn::LeftHand,
        Zone::CameraRightHand => camera.tools_on != CameraToolsOn::RightHand,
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
        Action::CameraMore => (tr(MORE).into(), tr("Turn the timer off, or record a 3D scene.").into()),
        Action::CameraToolsOn(CameraToolsOn::LeftHand) => (tr(LEFT_HAND).into(), tr("These tools float above your left hand.").into()),
        Action::CameraToolsOn(CameraToolsOn::RightHand) => (tr(RIGHT_HAND).into(), tr("These tools float above your right hand.").into()),
        Action::CameraToolsOn(CameraToolsOn::Camera) => (tr(CENTER).into(), tr("These tools go back over VRChat's camera.").into()),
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

/// Where a pressable item of the cluster is drawn: its middle and radius (a round button's circle, a chip's disc). The flight recorder's
/// `parts` line and the generous hit both measure from it, so they agree with what is drawn.
pub fn target(item: &Item) -> Option<(Pos2, f32)> {
    match item.look {
        Look::CameraOrb(_) => Some(orb_circle(item.rect)),
        Look::CameraChip(_) if item.action != Action::Idle => Some((item.rect.center(), item.rect.width().min(item.rect.height()) / 2.0)),
        _ => None,
    }
}

/// How far past its drawn circle a round button takes a laser, where no other part is nearer (batch 1207: a person's laser at human pace
/// lands a few millimetres off; the look does not change).
pub const ROUND_REACH: f32 = 1.28;
/// How far past the band's own edge an arc's cells reach, in the part's units (its chips' radius is 14).
pub const CELL_MARGIN: f32 = 6.0;

/// Which of one cluster part's items a laser at `p` (in the part's units, anywhere on its plane) is on, generously (batch 1207), and how
/// near: its distance from the item's middle over the item's drawn radius. Across parts the nearest wins (the smallest number), except
/// that an arc's chip owns its whole cell.
/// - Inside a drawn circle or disc: that item, under 1.
/// - An arc's chip: its whole cell of the band, the cells' borders midway between neighbouring chips and the ends half a step past the
///   last chips, across the band's full thickness and [`CELL_MARGIN`] more. Such a hit counts 1, so a cell beats a round button's reach
///   but never its drawn circle.
/// - A round button: within [`ROUND_REACH`] of its radius, counted as that ratio.
pub fn generous_hit(zone: Zone, items: &[Item], size: egui::Vec2, p: Pos2) -> Option<(usize, f32)> {
    fn take(best: &mut Option<(usize, f32)>, i: usize, key: f32) {
        if best.is_none_or(|(_, b)| key < b) {
            *best = Some((i, key));
        }
    }
    let mut best: Option<(usize, f32)> = None;
    for (i, item) in items.iter().enumerate() {
        if let Some((c, r)) = target(item) {
            let near = c.distance(p) / r.max(1.0);
            if near <= 1.0 || (matches!(item.look, Look::CameraOrb(_)) && near <= ROUND_REACH) {
                take(&mut best, i, near);
            }
        }
    }
    let arc = match zone {
        Zone::CameraTimer => Arc::Timer,
        Zone::CameraLength => Arc::Length,
        _ => return best,
    };
    let chips: Vec<(usize, Pos2, f32)> = items.iter().enumerate().filter(|(_, it)| matches!(it.look, Look::CameraChip(_))).filter_map(|(i, it)| target(it).map(|(c, r)| (i, c, r))).collect();
    match chips.as_slice() {
        [] => {}
        // One alone on its arc (a recording's Stop): its own shape and the margin round it.
        [(i, _, _)] => {
            if items[*i].rect.expand(CELL_MARGIN).contains(p) {
                take(&mut best, *i, 1.0);
            }
        }
        _ => {
            let line = arc_line(arc, size.x, size.y);
            let angle = |q: Pos2| (q.x - line.centre.x).atan2(line.centre.y - q.y);
            let mut by_angle: Vec<(f32, usize, Pos2, f32)> = chips.iter().map(|&(i, c, r)| (angle(c), i, c, r)).collect();
            by_angle.sort_by(|a, b| a.0.total_cmp(&b.0));
            let d = detail();
            let reach = d.chip_r + d.inset + CELL_MARGIN;
            let radius = line.centre.distance(by_angle[0].2);
            let (a, along) = (angle(p), line.centre.distance(p));
            if (along - radius).abs() <= reach {
                let n = by_angle.len();
                for k in 0..n {
                    let lo = if k == 0 { by_angle[0].0 - (by_angle[1].0 - by_angle[0].0) / 2.0 } else { (by_angle[k - 1].0 + by_angle[k].0) / 2.0 };
                    let hi = if k == n - 1 { by_angle[k].0 + (by_angle[k].0 - by_angle[k - 1].0) / 2.0 } else { (by_angle[k].0 + by_angle[k + 1].0) / 2.0 };
                    if (lo..hi).contains(&a) {
                        let (_, i, c, r) = by_angle[k];
                        // Its own disc keeps its nearness (under 1); the rest of the cell counts 1.
                        take(&mut best, i, (c.distance(p) / r.max(1.0)).min(1.0));
                    }
                }
            }
        }
    }
    best
}

/// How far, in its own radii, the part a laser pointed at last frame keeps it once the laser is off that part's circle (batch 1207, the
/// sandbox at 0.4-0.7 m/s: the aiming hand's laser trails the camera the other hand carries by 2-3 cm, and "…" lost 4 presses of 21
/// just past its cell).
pub const STICK_REACH: f32 = 2.4;

/// How far, in its own radii, the part shown pointed at in the frame before a trigger goes down takes that press (batch 1207 sandbox: a
/// laser held on a chip by a hand that follows the carried camera wanders 2.5-3.5 cm between two frames; what the person saw lit is what
/// they meant, and no one presses something in the frame it first lights).
pub const PRESS_REACH: f32 = 4.0;

/// One part of the cluster as a laser meets it (batch 1207, Astra's review of 9671e28c).
/// - `at`: where on the part's own drawn face, at its spring's pose, which is what the eye sees under the beam's end.
/// - `flat`: where on the cluster's one plane. It only keeps the part already lit when a spring moves it in depth.
/// - `along`: how far along the laser the part is met.
#[derive(Clone, Copy, Debug)]
pub struct Met<'a> {
    pub zone: Zone,
    pub items: &'a [Item],
    pub size: egui::Vec2,
    pub at: Pos2,
    pub flat: Option<Pos2>,
    pub along: f32,
}

/// How a laser can stay on an item it settled on (sandbox 1207e). A person pulls on what they saw lit, a reaction time later. A part that
/// stayed lit [`SETTLE_MS`] and was last held there within [`PRESS_MEMORY_MS`] keeps the laser within [`PRESS_REACH`] and takes the press
/// over one that only just lit. In 84 presses, the 6 lost all had the laser swing off the lit chip in the 30-90 ms between "lit" and the pull.
pub const SETTLE_MS: u64 = 80;
pub const PRESS_MEMORY_MS: u64 = 200;

/// How [`cluster_choice`] came to its item: `Graced` alone does not renew a settled item's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Firm,
    Graced,
}

/// Which item of which part a laser picks, as (part, item, how). `lit` is the part shown lit the frame before. `settled` is the part last lit
/// [`SETTLE_MS`] or more, while its memory lasts. `pressing` is true in the frame its trigger goes down. The checks run in this order:
/// 1. **A press** takes the settled part within [`PRESS_REACH`], else the part shown lit within it, even over another part's circle.
/// 2. **A painted circle or disc** the laser passes through, read on that part's own face. If several, the one nearest along the laser,
///    the one in front. A ray through a chip's drawn middle is that chip at any angle (Astra: on the shared plane it landed 18.6 mm away,
///    more than a chip's radius).
/// 3. **The lit part** keeps the laser within [`STICK_REACH`] of it, on its own face or on the one plane. A part that swims under the
///    laser, or that its spring moves in depth under a grazing laser, stays the one pointed at.
/// 4. **A settled part** keeps the laser within [`PRESS_REACH`] while its memory lasts (`Graced`).
/// 5. **The generous reach:** an arc's cell, a round button's reach. The nearest wins; an equal score goes to the lit part's zone, then
///    to the part nearer along the laser.
///
/// An empty background (Idle) is never picked.
pub fn cluster_choice(parts: &[Met], lit: Option<(Zone, Action)>, settled: Option<(Zone, Action)>, pressing: bool) -> Option<(usize, usize, Kept)> {
    let find = |key: Option<(Zone, Action)>| {
        key.filter(|(_, action)| *action != Action::Idle).and_then(|(zone, action)| {
            parts.iter().enumerate().find(|(_, m)| m.zone == zone).and_then(|(p, m)| m.items.iter().position(|it| it.action == action).map(|k| (p, k)))
        })
    };
    let within = |item: Option<(usize, usize)>, reach: f32| {
        item.filter(|&(p, k)| {
            let m = &parts[p];
            target(&m.items[k]).is_some_and(|(c, r)| c.distance(m.at) <= r * reach || m.flat.is_some_and(|f| c.distance(f) <= r * reach))
        })
    };
    let (lit_item, settled_item) = (find(lit), find(settled));
    let firm = |(p, k): (usize, usize)| (p, k, Kept::Firm);
    if pressing {
        if let Some(kept) = within(settled_item, PRESS_REACH).or_else(|| within(lit_item, PRESS_REACH)) {
            return Some(firm(kept));
        }
    }
    let mut drawn: Option<(f32, usize, usize)> = None;
    for (p, m) in parts.iter().enumerate() {
        for (k, item) in m.items.iter().enumerate() {
            if target(item).is_some_and(|(c, r)| c.distance(m.at) <= r) && drawn.is_none_or(|(along, ..)| m.along < along) {
                drawn = Some((m.along, p, k));
            }
        }
    }
    if let Some((_, p, k)) = drawn {
        return Some((p, k, Kept::Firm));
    }
    if let Some(kept) = within(lit_item, STICK_REACH) {
        return Some(firm(kept));
    }
    if let Some((p, k)) = within(settled_item, PRESS_REACH) {
        return Some((p, k, Kept::Graced));
    }
    let mut best: Option<((f32, bool, f32), usize, usize)> = None;
    for (p, m) in parts.iter().enumerate() {
        let Some((k, near)) = generous_hit(m.zone, m.items, m.size, m.at) else { continue };
        let key = (near, lit.map(|(zone, _)| zone) != Some(m.zone), m.along);
        if best.is_none_or(|(b, ..)| key < b) {
            best = Some((key, p, k));
        }
    }
    best.map(|(_, p, k)| (p, k, Kept::Firm))
}

fn draw_orb(p: &Painter, rect: Rect, orb: Orb, facts: &Facts, hovered: bool, pressed: bool) {
    let (c, radius) = orb_circle(rect);
    let small = matches!(orb, Orb::Hand(_) | Orb::Reposition | Orb::Center);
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
            let label = if looking { tr_ctx("stop looking for a code", "Stop") } else { tr("QR code") };
            (QR_TINT, if warn { icons::WARNING } else { icons::QR_CODE }, label.into())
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
        Orb::Hand(hand) => (Color32::WHITE, icons::HAND_PALM, tr(if hand == 0 { LEFT_HAND } else { RIGHT_HAND }).into()),
        // Until the avatar's pattern (b1206/camera-patterns) lands, a press cannot measure: greyed, and pointed it says why.
        Orb::Reposition if !super::super::camera_reposition::MEASURES => {
            off = true;
            (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr(REPOSITION).into())
        }
        // What the press did, as b1206/camera-reposition says it (its longer words in the caption under VRChat's buttons, `camera_words`).
        Orb::Reposition => {
            use super::super::camera_reposition::Shown;
            match facts.camera.reposition.unwrap_or_default() {
                Shown::Measuring => {
                    busy = true;
                    ring = Some(look::accent());
                    (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr("Repositioning…").into())
                }
                Shown::Done { .. } => {
                    ring = Some(look::accent());
                    (Color32::WHITE, icons::CHECK, tr("Repositioned").into())
                }
                Shown::Missed(_) => {
                    ring = Some(theme::WARN);
                    (Color32::WHITE, icons::EYE, tr("Look at the camera").into())
                }
                Shown::Idle => (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr(REPOSITION).into()),
            }
        }
        Orb::Center => (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr(CENTER).into()),
    };
    // Dimmed while another capture runs. A disabled one (`off`) stays opaque, its fill halfway to the band's and its icon grey: neither a hole
    // darker than the world (critic round 1) nor a pale disc over a sky (round 2).
    let fade = |col: Color32| if dim && !off { theme::alpha(col, 0.45) } else { col };
    let (hovered, pressed) = (hovered && !off, pressed && !off);
    let d = detail();
    let fill = if small {
        if pressed { theme::mix(d.chip, Color32::BLACK, 0.2) } else if hovered { theme::mix(d.chip, Color32::WHITE, 0.14) } else { d.chip }
    } else {
        theme::mix(look::TILE, tint, if pressed { 0.32 } else if hovered { 0.6 } else if ring.is_some() { 0.55 } else { 0.45 })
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
        None => glyph(p, c, if busy { icons::CIRCLE_NOTCH } else { icon }, radius * 2.0 * if small { SMALL_INK } else { ORB_INK } * if orb == Orb::Qr { 0.86 } else { 1.0 }, ink, orb == Orb::Hand(0) && !busy, false),
    }
    if off && matches!(orb, Orb::Picture(_)) {
        let at = c + vec2(radius * 0.72, -radius * 0.72);
        p.circle_filled(at, 9.0, look::TILE);
        widgets::icon(p, at, icons::LOCK_SIMPLE, 11.0, look::muted());
    }
    // Its name under it: the same gap under every button, the same size for every name; a disabled one's muted, whole (it says what it is).
    name(p, c.x, c.y + radius + LABEL_GAP, &label, rect.width() - 2.0, if off { look::muted() } else if dim { theme::alpha(look::label(), 0.45) } else { look::label() });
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
    let fill = if stopping { theme::mix(look::TILE, tint, 0.25) } else if pressed { theme::mix(tint, Color32::BLACK, 0.25) } else if hovered { theme::mix(tint, Color32::WHITE, 0.1) } else { theme::mix(look::TILE, tint, 0.78) };
    let round = look::radius(rect.height() / 2.0);
    p.rect_filled(rect, round, fill);
    if hovered {
        p.rect_stroke(rect.shrink(1.0), round, Stroke::new(1.5, Color32::from_white_alpha(160)), egui::StrokeKind::Middle);
    }
    let at = pos2(rect.left() + rect.height() * 0.55, rect.center().y);
    if stopping {
        widgets::icon(p, at, icons::CIRCLE_NOTCH, 16.0, look::muted());
    } else {
        p.rect_filled(Rect::from_center_size(at, egui::Vec2::splat(11.0)), look::radius(2.0), Color32::WHITE);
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
        // The icon's ink: bright pixels inside the circle.
        let mut ink_lo = pos2(f32::MAX, f32::MAX);
        let mut ink_hi = pos2(f32::MIN, f32::MIN);
        let mut mask = vec![false; w * h];
        for y in 0..foot.min(h) {
            for x in 0..w {
                let q = px[y * w + x];
                let inside = (pos2(x as f32 + 0.5, y as f32 + 0.5) - circle.center()).length() < circle.width() / 2.0 - 2.0 * ZOOM;
                if inside && q[0] > 215 && q[1] > 215 && q[2] > 215 {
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

    fn camera_reposition_measures() -> bool {
        super::super::super::camera_reposition::MEASURES
    }

    /// Batch 1207 (presses at human pace): an arc's chips own their whole cells of the band, borders midway between neighbours, the ends
    /// half a step past the last chips, across the band and its margin; nothing outside. The look is unchanged: the cells are only hits.
    #[test]
    fn each_arc_chip_owns_its_cell_of_the_band() {
        let d = detail();
        for zone in [Zone::CameraTimer, Zone::CameraLength] {
            let size = zone.units().size();
            let items = items(zone, size.x, size.y, &idle()).unwrap();
            let chips: Vec<(usize, Pos2)> = items.iter().enumerate().filter(|(_, it)| matches!(it.look, Look::CameraChip(_)) && it.action != Action::Idle).map(|(i, it)| (i, it.rect.center())).collect();
            assert!(chips.len() >= 3, "{zone:?}: {} chips", chips.len());
            let line = arc_line(if zone == Zone::CameraTimer { Arc::Timer } else { Arc::Length }, size.x, size.y);
            let angle = |q: Pos2| (q.x - line.centre.x).atan2(line.centre.y - q.y);
            let at = |a: f32, along: f32| pos2(line.centre.x + along * a.sin(), line.centre.y - along * a.cos());
            let radius = line.centre.distance(chips[0].1);
            let reach = d.chip_r + d.inset + CELL_MARGIN;
            for (k, &(i, c)) in chips.iter().enumerate() {
                let a = angle(c);
                let step = if k + 1 < chips.len() { angle(chips[k + 1].1) - a } else { a - angle(chips[k - 1].1) };
                assert_eq!(generous_hit(zone, &items, size, c).map(|h| h.0), Some(i), "{zone:?} chip {k} at its middle");
                // Just inside its cell's borders, at the band's inner and outer edge with the margin: still this chip.
                for da in [-0.49 * step, 0.49 * step] {
                    for dr in [-(reach - 0.5), 0.0, reach - 0.5] {
                        let p = at(a + da, radius + dr);
                        assert_eq!(generous_hit(zone, &items, size, p).map(|h| h.0), Some(i), "{zone:?} chip {k}: {p:?} (da {da:.3}, dr {dr})");
                    }
                }
                // Past the margin off the band, on this chip's angle: nothing of this part.
                for dr in [-(reach + 1.0), reach + 1.0] {
                    assert_eq!(generous_hit(zone, &items, size, at(a, radius + dr)), None, "{zone:?} chip {k} {dr} off the band");
                }
            }
            // Past the ends, beyond half a step: nothing.
            let (first, last) = (angle(chips[0].1), angle(chips[chips.len() - 1].1));
            let step = angle(chips[1].1) - first;
            assert_eq!(generous_hit(zone, &items, size, at(first - 0.6 * step, radius)), None);
            assert_eq!(generous_hit(zone, &items, size, at(last + 0.6 * step, radius)), None);
            // A cell's hit counts 1 (it beats a round button's reach, not a round button's own circle); its own disc keeps its nearness.
            assert!(generous_hit(zone, &items, size, at(first + 0.45 * step, radius)).unwrap().1 == 1.0);
            assert!(generous_hit(zone, &items, size, chips[0].1).unwrap().1 < 0.01);
        }
    }

    /// Batch 1207: a round button takes a laser up to [`ROUND_REACH`] of its radius from its middle, its name included in no way beyond that.
    #[test]
    fn round_buttons_reach_past_their_circle() {
        for zone in [Zone::CameraWorld, Zone::CameraPeople, Zone::CameraQr, Zone::CameraTranslate, Zone::CameraLeftHand, Zone::CameraRightHand, Zone::CameraReposition] {
            let size = zone.units().size();
            let items = items(zone, size.x, size.y, &idle()).unwrap();
            let (i, (c, r)) = items.iter().enumerate().find_map(|(i, it)| matches!(it.look, Look::CameraOrb(_)).then(|| (i, target(it).unwrap()))).unwrap();
            for dir in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0), vec2(0.6, 0.8)] {
                let near = generous_hit(zone, &items, size, c + dir * r * (ROUND_REACH - 0.02));
                assert_eq!(near.map(|h| h.0), Some(i), "{zone:?} {dir:?} within its reach");
                assert!(near.unwrap().1 > 1.0, "past the circle counts more than 1");
                assert_eq!(generous_hit(zone, &items, size, c + dir * r * (ROUND_REACH + 0.03)), None, "{zone:?} {dir:?} past its reach");
            }
            assert!(generous_hit(zone, &items, size, c).unwrap().1 < 0.01);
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
        let d = detail();
        for &(i, c, r) in &chips {
            // Straight out from the arc's middle, past the cell's reach: no part of its own, the pointed one keeps it.
            let out = (c - line.centre).normalized();
            let past = c + out * (d.chip_r + d.inset + CELL_MARGIN + 3.0);
            assert!(generous_hit(zone, &items, size, past).is_none_or(|(k, _)| k != i), "{i}: past its cell");
            let pick = |p: Pos2, lit: Option<Action>| choose(&[one(zone, &items, size, p)], lit.map(|a| (zone, a)), false).map(|h| h.1);
            assert_eq!(pick(past, Some(items[i].action)), Some(i), "{i}: kept past its cell");
            assert_eq!(pick(past, None), generous_hit(zone, &items, size, past).map(|h| h.0), "nothing held, nothing kept");
            let far = c + out * (r * STICK_REACH + 2.0);
            assert!(pick(far, Some(items[i].action)).is_none_or(|k| k != i), "{i}: let go beyond its reach");
        }
        // Over a neighbour's own circle the neighbour takes it, whoever was pointed at.
        for pair in chips.windows(2) {
            let ((a, _, _), (b, cb, _)) = (pair[0], pair[1]);
            assert_eq!(choose(&[one(zone, &items, size, cb)], Some((zone, items[a].action)), false).map(|h| h.1), Some(b));
        }
    }

    /// [`cluster_choice`] with nothing settled, as (part, item).
    fn choose(parts: &[Met], lit: Option<(Zone, Action)>, pressing: bool) -> Option<(usize, usize)> {
        cluster_choice(parts, lit, None, pressing).map(|(p, k, _)| (p, k))
    }

    /// Sandbox 1207e: the laser swung off the chip it had settled on in the 30-90 ms between "lit" and the pull. Within PRESS_REACH the
    /// settled chip keeps the laser (graced, so the trigger stays ours) and takes the press, also over an item that only just lit; past
    /// PRESS_REACH, or with no settled chip, nothing is kept.
    #[test]
    fn a_settled_chip_keeps_the_laser_and_the_press_through_a_swing() {
        let facts = idle();
        let zone = Zone::CameraTimer;
        let size = zone.units().size();
        let items = items(zone, size.x, size.y, &facts).expect("the timer's chips");
        let chips: Vec<(usize, Pos2, f32)> = items.iter().enumerate().filter(|(_, it)| matches!(it.look, Look::CameraChip(_))).filter_map(|(i, it)| target(it).map(|(c, r)| (i, c, r))).collect();
        let line = arc_line(Arc::Timer, size.x, size.y);
        let (a, ca, ra) = chips[0];
        let out = (ca - line.centre).normalized();
        let swung = ca + out * ra * (PRESS_REACH - 0.5);
        let settled = Some((zone, items[a].action));
        let at = |p: Pos2| [one(zone, &items, size, p)];
        assert!(generous_hit(zone, &items, size, swung).is_none() && choose(&at(swung), None, false).is_none(), "off every item");
        assert_eq!(cluster_choice(&at(swung), None, settled, false), Some((0, a, Kept::Graced)), "kept, graced");
        assert_eq!(cluster_choice(&at(swung), None, settled, true), Some((0, a, Kept::Firm)), "and pressed");
        let far = ca + out * ra * (PRESS_REACH + 0.5);
        assert_eq!(cluster_choice(&at(far), None, settled, false), None, "let go past its reach");
        // A neighbour lit for a frame on the swing: the press still takes the settled one.
        let (b, cb, _) = chips[1];
        let near_b = cb + (ca - cb).normalized() * 0.5;
        if ca.distance(near_b) <= ra * PRESS_REACH {
            assert_eq!(cluster_choice(&at(near_b), Some((zone, items[b].action)), settled, true).map(|h| h.1), Some(a));
            assert_eq!(cluster_choice(&at(near_b), Some((zone, items[b].action)), settled, false).map(|h| h.1), Some(b), "lit, not pressed");
        }
    }

    /// One part met by a laser at `at`, alone and with no one-plane reading.
    fn one(zone: Zone, items: &[Item], size: egui::Vec2, at: Pos2) -> Met<'_> {
        Met { zone, items, size, at, flat: None, along: 0.5 }
    }

    /// Astra's review of 9671e28c, across parts.
    /// - A chip whose spring moved it in depth under a grazing laser stays lit by its one-plane reading, though its own face reads it far off.
    /// - On equal cells of two arcs the lit one keeps the laser, whichever is listed first.
    /// - A painted disc in front wins over one behind.
    /// - An empty background is never picked.
    #[test]
    fn across_parts_the_painted_one_then_the_lit_one_wins() {
        let facts = idle();
        let (timer, length) = (Zone::CameraTimer, Zone::CameraLength);
        let (ts, ls) = (timer.units().size(), length.units().size());
        let ti = items(timer, ts.x, ts.y, &facts).expect("the timer's chips");
        let li = items(length, ls.x, ls.y, &facts).expect("the length's chips");
        let chip = |items: &[Item]| items.iter().enumerate().find_map(|(i, it)| (matches!(it.look, Look::CameraChip(_)) && target(it).is_some()).then(|| (i, target(it).unwrap())));
        let (ta, (tc, tr)) = chip(&ti).unwrap();
        let (la, (lc, _)) = chip(&li).unwrap();
        let far_off = tc + egui::vec2(0.0, tr * (STICK_REACH + 3.0));
        // Depth: its own face reads the laser far off the lit chip; the one plane still on it.
        let deep = Met { zone: timer, items: &ti, size: ts, at: far_off, flat: Some(tc), along: 0.4 };
        assert_eq!(choose(&[deep], Some((timer, ti[ta].action)), false), Some((0, ta)), "kept through a spring's depth");
        assert_ne!(choose(&[Met { flat: None, ..deep }], Some((timer, ti[ta].action)), false), Some((0, ta)), "with no one-plane reading it lets go");
        // A press: the lit chip within PRESS_REACH even over another part's disc.
        let near_lit = tc + egui::vec2(0.0, tr * (PRESS_REACH - 0.5));
        let parts = [Met { zone: timer, items: &ti, size: ts, at: near_lit, flat: None, along: 0.4 }, Met { zone: length, items: &li, size: ls, at: lc, flat: None, along: 0.39 }];
        assert_eq!(choose(&parts, Some((timer, ti[ta].action)), true), Some((0, ta)), "the press takes what was lit");
        assert_eq!(choose(&parts, Some((timer, ti[ta].action)), false), Some((1, la)), "without a press, the painted disc under the laser");
        // Two painted discs: the one in front.
        let both = [Met { zone: timer, items: &ti, size: ts, at: tc, flat: None, along: 0.40 }, Met { zone: length, items: &li, size: ls, at: lc, flat: None, along: 0.38 }];
        assert_eq!(choose(&both, None, false), Some((1, la)));
        // Equal cells: the lit zone first, whichever part is listed first.
        let cell = |items: &[Item], zone: Zone, size: egui::Vec2, c: Pos2, r: f32| {
            (1..40).map(|n| c + egui::vec2(0.0, -r * (1.0 + n as f32 * 0.1))).find(|p| generous_hit(zone, items, size, *p).is_some_and(|(_, near)| near == 1.0)).expect("a cell past the disc")
        };
        let (tcell, lcell) = (cell(&ti, timer, ts, tc, tr), cell(&li, length, ls, lc, chip(&li).unwrap().1 .1));
        let cells = [Met { zone: timer, items: &ti, size: ts, at: tcell, flat: None, along: 0.4 }, Met { zone: length, items: &li, size: ls, at: lcell, flat: None, along: 0.4 }];
        assert_eq!(choose(&cells, Some((length, Action::Idle)), false).map(|h| h.0), Some(1), "the lit zone wins a tie");
        assert_eq!(choose(&cells, Some((timer, Action::Idle)), false).map(|h| h.0), Some(0));
        // An empty corner, with the lit item Idle: nothing.
        let corner = Met { zone: timer, items: &ti, size: ts, at: pos2(0.5, 0.5), flat: None, along: 0.4 };
        assert_eq!(choose(&[corner], Some((timer, Action::Idle)), true), None);
    }

    /// The press in the frame its trigger goes down takes the chip shown lit the frame before, while the laser is within PRESS_REACH of it,
    /// even over a neighbour; beyond that, or with nothing shown, the laser's own place decides.
    #[test]
    fn a_press_takes_the_chip_shown_lit_the_frame_before() {
        let facts = idle();
        let zone = Zone::CameraTimer;
        let size = zone.units().size();
        let items = items(zone, size.x, size.y, &facts).expect("the timer's chips");
        let chips: Vec<(usize, Pos2, f32)> = items.iter().enumerate().filter(|(_, it)| matches!(it.look, Look::CameraChip(_))).filter_map(|(i, it)| target(it).map(|(c, r)| (i, c, r))).collect();
        for pair in chips.windows(2) {
            let ((a, ca, ra), (b, cb, _)) = (pair[0], pair[1]);
            let towards = (cb - ca).normalized();
            let within = ca + towards * (ra * PRESS_REACH - 1.0);
            let pick = |p: Pos2, lit: Option<Action>, pressing: bool| choose(&[one(zone, &items, size, p)], lit.map(|a| (zone, a)), pressing).map(|h| h.1);
            assert_eq!(pick(within, Some(items[a].action), true), Some(a), "{a}: shown lit, taken within reach");
            let beyond = ca + towards * (ra * PRESS_REACH + 1.0);
            assert_eq!(pick(beyond, Some(items[a].action), true), pick(beyond, Some(items[a].action), false), "{a}: beyond reach, where the laser is");
            assert_eq!(pick(cb, None, true), Some(b), "nothing shown: where the laser is");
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
