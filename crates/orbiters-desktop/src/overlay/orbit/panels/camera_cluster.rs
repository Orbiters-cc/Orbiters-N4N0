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

/// A chip's radius, in the panel's units (about 23 mm across: a laser's size from arm's length).
pub const CHIP_R: f32 = 16.0;
/// How thick an arc's backing is.
const BAND: f32 = 40.0;
/// The lengths, as the Capture page has them.
pub const LENGTHS: [Photo3dLength; 3] = [Photo3dLength::Quick, Photo3dLength::Standard, Photo3dLength::Full];

/// An arc through `n` chips in a part `w` x `h`: its centre, radius, and the chips' centres, left to right. The outer chips lower than the inner
/// ones, as drawn: a gentle smile turned over.
fn arc(w: f32, h: f32, n: usize) -> (Pos2, f32, Vec<Pos2>) {
    let (half, mid) = (w / 2.0, n as f32 / 2.0 - 0.5);
    let (spread, outer_y, rise) = if n == 3 { (40.0, 56.0, 8.0) } else { (w * 0.335, h - 30.0, 14.0) };
    let at = |k: usize| {
        let t = (k as f32 - mid) / mid.max(0.5);
        let dx = spread * t;
        // A circle through the outer and the middle points (exact for both), its centre on the middle line.
        (dx, outer_y - rise * (1.0 - t * t))
    };
    // From the outer chip and the top of the arc (dx 0, outer_y - rise).
    let (dxo, yo) = (spread, outer_y);
    let yi = outer_y - rise;
    let cy = (dxo * dxo + yo * yo - yi * yi) / (2.0 * (yo - yi));
    let radius = cy - yi;
    let chips = (0..n)
        .map(|k| {
            let (dx, _) = at(k);
            // On the circle itself, so that the band runs through every chip's middle.
            pos2(half + dx, cy - (radius * radius - dx * dx).max(0.0).sqrt())
        })
        .collect();
    (pos2(half, cy), radius, chips)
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
            let (_, _, at) = arc(w, h, 4);
            // Three chips with "…" open sit on the first, second and last places.
            let places: Vec<Pos2> = if chips.len() == 3 { vec![at[0], at[1], at[3]] } else { at };
            for ((chip, action), c) in chips.into_iter().zip(places) {
                out.push(Item { action, rect: Rect::from_center_size(c, vec2(CHIP_R * 2.0 + 6.0, CHIP_R * 2.0 + 6.0)), look: Look::CameraChip(chip) });
            }
            Some(out)
        }
        Zone::CameraLength => {
            let mut out = vec![Item { action: Action::Idle, rect: whole, look: Look::CameraArc(Arc::Length) }];
            let (_, _, at) = arc(w, h, 3);
            for (length, c) in LENGTHS.into_iter().zip(at) {
                out.push(Item { action: Action::PictureLengthSet(length), rect: Rect::from_center_size(c, vec2(CHIP_R * 2.0 + 6.0, CHIP_R * 2.0 + 6.0)), look: Look::CameraChip(Chip::Length(length)) });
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
        Action::CameraReposition => (tr(REPOSITION).into(), tr("Puts these tools back on VRChat's camera if they sit off it.").into()),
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
    let d = rect.width().min(rect.height() - 24.0);
    (pos2(rect.center().x, rect.top() + d / 2.0), d / 2.0)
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
        Orb::Reposition => (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr(REPOSITION).into()),
        Orb::Center => (Color32::WHITE, icons::CROSSHAIR_SIMPLE, tr(CENTER).into()),
    };
    let fade = |col: Color32| if dim { theme::alpha(col, 0.45) } else { col };
    let (hovered, pressed) = (hovered && !off, pressed && !off);
    let fill = if off {
        theme::mix(look::TILE, Color32::from_gray(120), 0.18)
    } else if small {
        theme::mix(look::TILE, Color32::WHITE, if pressed { 0.12 } else if hovered { 0.32 } else { 0.22 })
    } else {
        theme::mix(look::TILE, tint, if pressed { 0.32 } else if hovered { 0.6 } else if ring.is_some() { 0.55 } else { 0.45 })
    };
    // A soft shade under it, so that it reads over a bright world as well as a dark one.
    p.circle_filled(c + vec2(0.0, 1.5), radius + 1.0, theme::alpha(Color32::BLACK, if dim { 0.12 } else { 0.28 }));
    p.circle_filled(c, radius, fade(fill));
    if let Some(lit) = ring {
        p.circle_stroke(c, radius - 1.5, Stroke::new(3.0, fade(lit)));
    } else if hovered {
        p.circle_stroke(c, radius - 1.0, Stroke::new(2.0, Color32::from_white_alpha(170)));
    }
    let ink = if off { theme::fg_4() } else { fade(Color32::WHITE) };
    match number {
        Some((s, of)) => {
            // The seconds left, and how much of the timer is left as a ring.
            super::text(p, c, Align2::CENTER_CENTER, &s.to_string(), radius * 0.78, weight::BOLD, Color32::WHITE);
            progress_ring(p, c, radius - 1.5, s as f32 / of as f32, Color32::WHITE);
        }
        None => widgets::icon(p, c, if busy { icons::CIRCLE_NOTCH } else { icon }, radius * if small { 0.95 } else { 0.86 }, ink),
    }
    if off && matches!(orb, Orb::Picture(_)) {
        let at = c + vec2(radius * 0.72, -radius * 0.72);
        p.circle_filled(at, 9.0, look::TILE);
        widgets::icon(p, at, icons::LOCK_SIMPLE, 11.0, look::muted());
    }
    // Its name under it, as large as fits its part.
    let mut size = if small { 10.5 } else if radius > 45.0 { 12.5 } else { 11.5 };
    let room = rect.width() - 2.0;
    while size > 8.5 && p.layout_no_wrap(label.clone(), look::font(size, weight::SEMIBOLD), ink).size().x > room {
        size -= 0.5;
    }
    let font = look::font(size, weight::SEMIBOLD);
    let words = fit(p, &label, &font, room);
    let at = pos2(rect.center().x, (c.y + radius + 12.0).min(rect.bottom() - 9.0));
    // Held off the world by a soft dark edge: nothing is behind the name.
    p.text(at + vec2(0.0, 1.0), Align2::CENTER_CENTER, &words, font.clone(), theme::alpha(Color32::BLACK, 0.55));
    p.text(at, Align2::CENTER_CENTER, words, font, if off { theme::fg_4() } else { fade(look::label()) });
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
    let n = if arc_of == Arc::Timer { 4 } else { 3 };
    let (centre, radius, chips) = arc(w, h, n);
    let (first, last) = (chips[0], chips[n - 1]);
    // The band from a little before the first chip to a little after the last, along the circle through them.
    let angle = |q: Pos2| (q.x - centre.x).atan2(centre.y - q.y);
    let past = (CHIP_R + 2.0) / radius;
    let (a0, a1) = (angle(first) - past, angle(last) + past);
    let steps = 40;
    let band: Vec<Pos2> = (0..=steps).map(|k| {
        let a = a0 + (a1 - a0) * k as f32 / steps as f32;
        rect.min + vec2(centre.x + radius * a.sin(), centre.y - radius * a.cos())
    }).collect();
    let fill = theme::alpha(look::TILE, 0.86);
    p.add(Shape::line(band.clone(), Stroke::new(BAND, fill)));
    for end in [band[0], band[steps]] {
        p.circle_filled(end, BAND / 2.0, fill);
    }
    // Its name over it: Timer (More while "…" is open, Recording while one runs), or Quality with "duration" under it.
    let ink = look::label();
    let shade = theme::alpha(Color32::BLACK, 0.55);
    let name = match arc_of {
        Arc::Timer if stop_shown(facts) => tr(RECORDING),
        Arc::Timer if facts.camera.more => tr(MORE),
        Arc::Timer => tr(TIMER),
        Arc::Length => tr(QUALITY),
    };
    let font = look::font(11.5, weight::SEMIBOLD);
    let words = fit(p, name, &font, w - 8.0);
    let top = rect.top() + 9.0;
    p.text(pos2(rect.center().x, top + 1.0), Align2::CENTER_CENTER, &words, font.clone(), shade);
    p.text(pos2(rect.center().x, top), Align2::CENTER_CENTER, words, font, ink);
    if arc_of == Arc::Length {
        let small = look::font(8.0, weight::MEDIUM);
        let words = fit(p, tr(DURATION), &small, w - 8.0);
        p.text(pos2(rect.center().x, top + 12.0), Align2::CENTER_CENTER, words, small, look::muted());
        // Each chip's seconds under it.
        for (length, c) in LENGTHS.into_iter().zip(&chips) {
            let at = rect.min + c.to_vec2() + vec2(0.0, CHIP_R + 14.0);
            let font = look::font(10.0, weight::SEMIBOLD);
            let words = format!("{} s", super::length_seconds(length));
            p.text(at + vec2(0.0, 1.0), Align2::CENTER_CENTER, &words, font.clone(), shade);
            p.text(at, Align2::CENTER_CENTER, words, font, if facts.length == length { Color32::WHITE } else { look::muted() });
        }
    }
}

fn draw_chip(p: &Painter, rect: Rect, chip: Chip, facts: &Facts, hovered: bool, pressed: bool) {
    if chip == Chip::Rec {
        draw_rec(p, rect, facts, hovered, pressed);
        return;
    }
    let c = rect.center();
    let lit = match chip {
        Chip::Timer(t) => facts.timer == t && (t > 0 || facts.camera.more),
        Chip::More(open) => open,
        Chip::Length(l) => facts.length == l,
        Chip::Record | Chip::Rec => false,
    };
    let locked = facts.no_kit && matches!(chip, Chip::Timer(t) if t > 0);
    let fill = if locked {
        theme::mix(look::TILE, Color32::WHITE, 0.1)
    } else if lit {
        if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else if hovered { theme::mix(look::accent(), Color32::WHITE, 0.12) } else { look::accent() }
    } else {
        theme::mix(look::TILE, Color32::WHITE, if pressed { 0.14 } else if hovered { 0.4 } else { 0.27 })
    };
    p.circle_filled(c, CHIP_R, fill);
    if hovered {
        p.circle_stroke(c, CHIP_R - 0.75, Stroke::new(1.5, Color32::from_white_alpha(190)));
    }
    let ink = if locked { theme::fg_4() } else if lit { look::on_accent() } else { Color32::WHITE };
    match chip {
        // Off as a glyph: its word does not fit a chip in every language ("Ninguno"); pointed, the caption says "No timer".
        Chip::Timer(0) => widgets::icon(p, c, icons::PROHIBIT, 16.0, ink),
        Chip::Timer(t) => {
            super::text(p, c + vec2(0.0, -3.5), Align2::CENTER_CENTER, &t.to_string(), 12.5, weight::BOLD, ink);
            super::text(p, c + vec2(0.0, 7.0), Align2::CENTER_CENTER, "s", 8.5, weight::SEMIBOLD, ink);
        }
        Chip::More(_) => widgets::icon(p, c, icons::DOTS_THREE, 17.0, ink),
        Chip::Record => {
            let busy = facts.capture_busy;
            p.circle_stroke(c, 8.5, Stroke::new(1.6, theme::alpha(theme::REC, if busy { 0.3 } else { 0.7 })));
            p.circle_filled(c, 5.5, if busy { theme::fg_4() } else { theme::REC });
        }
        Chip::Length(l) => {
            let icon = match l {
                Photo3dLength::Quick => icons::SQUARE,
                Photo3dLength::Standard => icons::GRID_FOUR,
                Photo3dLength::Full => icons::DOTS_NINE,
            };
            widgets::icon(p, c, icon, 17.0, ink);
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

    /// Every chip of an arc lies inside its part, clear of the others and of the arc's name over it, at the sizes the zones give.
    #[test]
    fn the_arcs_chips_fit_their_part() {
        for (zone, n) in [(Zone::CameraTimer, 4), (Zone::CameraLength, 3)] {
            let size = zone.units().size();
            let (_, _, chips) = arc(size.x, size.y, n);
            for (k, c) in chips.iter().enumerate() {
                let r = Rect::from_center_size(*c, vec2(CHIP_R * 2.0, CHIP_R * 2.0));
                assert!(Rect::from_min_size(pos2(0.0, 0.0), size).contains_rect(r), "{zone:?} chip {k} at {c:?} leaves {size:?}");
                assert!(r.top() >= if n == 3 { 28.0 } else { 18.0 }, "{zone:?} chip {k} under its name");
                for d in &chips[k + 1..] {
                    assert!(c.distance(*d) >= CHIP_R * 2.0 + 4.0, "{zone:?} chips {k} touch");
                }
            }
            // A gentle arch: the outer chips lower than the inner ones.
            assert!(chips[0].y > chips[n / 2].y && (chips[0].y - chips[n - 1].y).abs() < 0.01, "{zone:?} {chips:?}");
        }
    }
}
