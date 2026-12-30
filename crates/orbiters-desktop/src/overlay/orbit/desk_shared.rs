//! What the desktop's panels are made of on every system: decided and drawn the same over VRChat's window on Windows ([`super::desktop`]) and on a Mac
//! ([`super::desktop_mac`]). No window, no key and no capture is here: those are each system's own.

#[cfg(any(windows, target_os = "macos", test))]
pub(super) mod hand;

use orbiters_core::app_log::OrLog as _;
use super::zones::{self, Around, Placed, Zone};
use super::{Panel, Panels};
use egui::{Pos2, Vec2};
use orbiters_i18n::mark;
use std::sync::Arc;

/// The floating badge of a video being recorded: its size, before the window's zoom.
#[cfg(any(windows, target_os = "macos"))]
pub(super) const BADGE_SIZE: Vec2 = egui::vec2(330.0, 42.0);

/// With the line about the microphone under it ([`crate::overlay::mic_line`]).
#[cfg(any(windows, target_os = "macos"))]
const BADGE_LINE_SIZE: Vec2 = egui::vec2(330.0, 118.0);

/// The badge's size for the whole of a video: its window is never made again during one.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn badge_size(status: &crate::state::VideoRecStatus) -> Vec2 {
    if status.mic_line { BADGE_LINE_SIZE } else { BADGE_SIZE }
}

#[cfg(any(windows, target_os = "macos"))]
fn badge_line() -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(2.0, BADGE_SIZE.y - 2.0), (BADGE_LINE_SIZE - egui::vec2(2.0, 6.0)).to_pos2())
}

/// What a press on the badge does.
#[cfg(any(windows, target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum BadgePress {
    Stop,
    Mic(crate::state::VideoMic),
}

#[cfg(any(windows, target_os = "macos"))]
fn badge_part(from_right: f32, width: f32) -> egui::Rect {
    let rect = egui::Rect::from_min_size(Pos2::ZERO, BADGE_SIZE).shrink(2.0);
    egui::Rect::from_min_max(egui::pos2(rect.right() - from_right - width, rect.top() + 5.0), egui::pos2(rect.right() - from_right, rect.bottom() - 5.0))
}

/// Its chips and what each does, as it shows `status`.
#[cfg(any(windows, target_os = "macos"))]
pub(super) fn badge_chips(status: &crate::state::VideoRecStatus) -> Vec<(BadgePress, egui::Rect)> {
    if !matches!(status.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording) {
        return Vec::new();
    }
    let mut chips = vec![(BadgePress::Stop, badge_part(6.0, 68.0))];
    if let Some(mic) = status.microphone(false) {
        // Its mark alone where the badge has something else to say.
        chips.push((BadgePress::Mic(mic), badge_part(80.0, if badge_tag(status).is_some() { 40.0 } else { 104.0 })));
    }
    chips
}

/// What a press at `at` (the badge's own units) does.
#[cfg(any(windows, target_os = "macos"))]
pub(super) fn badge_press(status: &crate::state::VideoRecStatus, at: Pos2) -> Option<BadgePress> {
    let line = status.mic_waits.then(|| (BadgePress::Mic(crate::state::VideoMic::On), crate::overlay::mic_line::button(badge_line())));
    badge_chips(status).into_iter().chain(line).find(|(_, chip)| {
        let radius = chip.height() / 2.0;
        at.distance_sq(chip.shrink(radius).clamp(at)) <= radius * radius
    }).map(|(press, _)| press)
}

/// What the badge says beside the time: what is wrong with the video.
#[cfg(any(windows, target_os = "macos"))]
fn badge_tag(status: &crate::state::VideoRecStatus) -> Option<&'static str> {
    if status.state != crate::state::VideoRecState::Recording {
        None
    } else if status.picture_hidden {
        Some(orbiters_i18n::tr("VRChat not in view"))
    } else {
        status.no_game_sound.then(|| orbiters_i18n::tr("No game sound"))
    }
}

/// What the badge's picture is made of: painted again when it changes.
#[cfg(any(windows, target_os = "macos"))]
pub(super) type BadgeLook = (u64, crate::state::VideoRecState, u64, Option<crate::state::VideoMic>, Option<&'static str>, bool);

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn badge_look(status: &crate::state::VideoRecStatus) -> BadgeLook {
    (status.session, status.state, status.seconds, status.microphone(false), badge_tag(status), status.mic_waits)
}

#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn video_badge<'canvas>(canvas: &'canvas mut crate::overlay::Canvas, status: &crate::state::VideoRecStatus) -> &'canvas [u8] {
    use crate::state::{VideoMic, VideoRecState};
    use egui::{pos2, Align2, Color32};
    use orbiters_ui::theme::{self, weight};
    let secs = status.seconds as u32;
    let label = match status.state {
        VideoRecState::Starting => orbiters_i18n::tr("Starting…").to_string(),
        VideoRecState::Stopping => orbiters_i18n::tr("Stopping…").to_string(),
        VideoRecState::Recording => format!("{:02}:{:02}", secs / 60, secs % 60),
        VideoRecState::Idle => String::new(),
    };
    let tag = badge_tag(status);
    let text = tag.map_or_else(|| label.clone(), |tag| format!("{label} · {tag}"));
    let chips = badge_chips(status);
    canvas.paint(0.0, |painter| {
        let rect = egui::Rect::from_min_size(Pos2::ZERO, BADGE_SIZE).shrink(2.0);
        let radius = rect.height() / 2.0;
        let whole = if status.mic_waits { egui::Rect::from_min_size(Pos2::ZERO, BADGE_LINE_SIZE).shrink(2.0) } else { rect };
        painter.rect_filled(whole, radius, theme::mix(Color32::from_rgba_unmultiplied(18, 20, 26, 236), theme::REC, 0.22));
        if status.mic_waits {
            crate::overlay::mic_line::paint(painter, badge_line(), 13.5, Color32::WHITE);
        }
        painter.rect_stroke(whole, radius, egui::Stroke::new(1.5, theme::alpha(theme::REC, 0.85)), egui::StrokeKind::Inside);
        let cy = rect.center().y;
        painter.circle_filled(pos2(rect.left() + 18.0, cy), 5.5, theme::REC);
        let left = rect.left() + 32.0;
        let room = chips.iter().map(|(_, chip)| chip.left() - 8.0).fold(rect.right() - 12.0, f32::min) - left;
        let font = super::panels::look::font(if tag.is_some() { 12.0 } else { 13.5 }, weight::BOLD);
        painter.text(pos2(left, cy), Align2::LEFT_CENTER, super::panels::fit(painter, &text, &font, room), font, Color32::WHITE);
        for (press, chip) in &chips {
            let round = chip.height() / 2.0;
            let font = super::panels::look::font(12.5, weight::BOLD);
            match press {
                BadgePress::Stop => {
                    painter.rect_filled(*chip, round, theme::REC);
                    painter.text(chip.center(), Align2::CENTER_CENTER, orbiters_i18n::tr_ctx("stop recording", "Stop"), font, Color32::WHITE);
                }
                BadgePress::Mic(mic) => {
                    let ink = match mic {
                        VideoMic::On => Color32::WHITE,
                        VideoMic::Off => theme::alpha(Color32::WHITE, 0.6),
                        VideoMic::Missing => theme::WARN,
                    };
                    painter.rect_filled(*chip, round, theme::alpha(Color32::WHITE, if *mic == VideoMic::On { 0.2 } else { 0.08 }));
                    if tag.is_some() {
                        orbiters_ui::widgets::icon(painter, chip.center(), mic.icon(), 15.0, ink);
                        continue;
                    }
                    let words = super::panels::fit(painter, mic.says(), &font, chip.width() - 38.0);
                    let wide = painter.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
                    let from = chip.center().x - (wide + 19.0) / 2.0;
                    orbiters_ui::widgets::icon(painter, pos2(from + 7.0, cy), mic.icon(), 14.0, ink);
                    painter.text(pos2(from + 19.0, cy), Align2::LEFT_CENTER, words, font, ink);
                }
            }
        }
    })
}

/// What the loop decides from VRChat's window and the keyboard's owner, each turn (REQUEST15 item 1): whether ours show at all, and whether VRChat has the keyboard.
/// Before, ours went the moment another program had the keyboard (`in_front` = VRChat in front): now they stay as long as VRChat's window is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Presence {
    /// Ours show: VRChat's window is there, not minimised, not hidden, not in exclusive full screen.
    pub(crate) show: bool,
    /// The keyboard is VRChat's (or a window of ours has it): the keys of ours (Esc and R for its menus, 1 to 6 on the ring, Left Alt, Alt+F7 to F9) are read, the
    /// pointer's hook may take the mouse, and ours are topmost. Otherwise none of that: what is typed is for the program in front.
    pub(crate) keyboard: bool,
}

impl Presence {
    pub(crate) fn of(found: bool, on_screen: bool, exclusive: bool, front_is_game_or_ours: bool) -> Self {
        let show = found && on_screen && !exclusive;
        Self { show, keyboard: show && front_is_game_or_ours }
    }
}

/// How long desktop panels stay closed before idle caches, hidden windows/buffers, and widget atlases are evicted.
#[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
pub(super) const IDLE_EVICT: std::time::Duration = std::time::Duration::from_secs(20);

/// Tracks how long the desktop overlay's menus have stayed closed so idle caches are evicted once per closed spell
/// (after [`IDLE_EVICT`], in every mode).
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
#[derive(Default)]
pub(super) struct IdleEviction {
    since: Option<std::time::Instant>,
    evicted: bool,
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
impl IdleEviction {
    /// Records a turn with no panels open. Returns `true` exactly once when the idle dwell has elapsed.
    pub(super) fn closed(&mut self, now: std::time::Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        if !self.evicted && now.saturating_duration_since(since) >= IDLE_EVICT {
            self.evicted = true;
            true
        } else {
            false
        }
    }

    /// Resets the dwell timer when any panel opens again.
    pub(super) fn active(&mut self) {
        self.since = None;
        self.evicted = false;
    }
}

/// Whether the scroll wheel picks a cell of the ring, with no key held (`desktop::scroll`). Off since dev.25: in dev.24 a scroll's click that opened a sheet froze the
/// panels once on the real game, and the cause is not proven yet. Left Alt and the number keys work as ever.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) const SCROLL_TO_PICK: bool = false;

/// What the caption says with nothing pointed at, which someone who has seen it often enough no longer needs in full.
#[derive(Default)]
pub(super) struct Hints {
    /// How often Left Alt was used on the ring, and how often the Quick Menu opened, since this started.
    pointed: u32,
    openings: u32,
    was_open: Option<Around>,
    was_pointing: bool,
}

impl Hints {
    /// How many times the full words show.
    const FULL: u32 = 3;

    pub(super) fn follow(&mut self, open: Option<Around>, pointing: bool) {
        if open != self.was_open && open == Some(Around::QuickMenu) {
            self.openings += 1;
        }
        if pointing && !self.was_pointing {
            self.pointed += 1;
        }
        (self.was_open, self.was_pointing) = (open, pointing);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn now(&self, open: Option<Around>, pointing: bool) -> Option<(&'static str, &'static str)> {
        match open {
            // Now the ring takes the mouse: it said so, it says so.
            Some(Around::Wheel) if pointing && self.pointed <= Self::FULL => Some((mark("Click a tool"), "")),
            Some(Around::Wheel) if pointing => None,
            // The scroll wheel first, where it is on: it needs no key (round 12's judges: Left Alt was the friction of the desktop's wheel).
            Some(Around::Wheel) if SCROLL_TO_PICK && self.pointed < Self::FULL => Some((mark("Scroll to pick a tool, then click"), mark("Or hold Left Alt to point; keys 1 to 6"))),
            Some(Around::Wheel) if SCROLL_TO_PICK => Some((mark("Scroll to pick, or hold Left Alt"), "")),
            Some(Around::Wheel) if self.pointed < Self::FULL => Some((mark("Hold Left Alt, then click a tool"), mark("Or press its number, 1 to 6, from the top clockwise"))),
            Some(Around::Wheel) => Some((mark("Left Alt to click, or a number"), "")),
            // Says what this is, and that it is not VRChat's.
            Some(Around::QuickMenu) if self.openings <= Self::FULL => Some((mark("Your tools"), mark("Worlds in 3D, videos, instances and 3D pictures."))),
            _ => None,
        }
    }

    /// The same on a Mac. `keyless`: its engine lets the mouse go in the Quick Menu, and the ring round the wheel is picked by pushing past the wheel's edge, opened as it says;
    /// `None`: an engine that holds the mouse for as long as VRChat is in front, its Quick Menu included, where nobody can guess the key that frees it. Its ring has as many
    /// cells as VRChat's camera gives it ([`super::Panels::on_a_mac`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn now_on_a_mac(&self, open: Option<Around>, pointing: bool, keyless: Option<orbiters_core::settings::WheelPick>) -> Option<(&'static str, &'static str)> {
        use orbiters_core::settings::WheelPick;
        if let Some(pick) = keyless {
            let opens = match pick {
                WheelPick::Both => mark("Scroll one notch or rest on it to open it"),
                WheelPick::Scroll => mark("Scroll one notch to open it"),
                WheelPick::Rest => mark("Rest on it to open it"),
            };
            return match open {
                Some(Around::Wheel) if pointing && self.pointed <= Self::FULL => Some((opens, "")),
                Some(Around::Wheel) if pointing => None,
                Some(Around::Wheel) if self.pointed < Self::FULL => Some((mark("Push past the wheel's edge to a tool"), opens)),
                Some(Around::Wheel) => Some((mark("Push past the edge, or a number"), "")),
                Some(Around::QuickMenu) if self.openings <= Self::FULL => Some((mark("Your tools"), mark("Worlds in 3D, videos, instances and 3D pictures."))),
                _ => None,
            };
        }
        match open {
            Some(Around::Wheel | Around::QuickMenu) if pointing && self.pointed <= Self::FULL => Some((mark("Click a tool"), "")),
            Some(Around::Wheel | Around::QuickMenu) if pointing => None,
            Some(Around::Wheel) if self.pointed < Self::FULL => Some((mark("Hold Left Option, then click a tool"), mark("Or press its number, 1 to 5, from the top clockwise"))),
            Some(Around::Wheel) => Some((mark("Left Option to click, or a number"), "")),
            Some(Around::QuickMenu) if self.pointed < Self::FULL => Some((mark("Hold Left Option, then click a tool"), mark("Worlds in 3D, videos, instances and pictures."))),
            Some(Around::QuickMenu) => Some((mark("Left Option to click"), "")),
            _ => None,
        }
    }
}

/// Which panel the point (window pixels) is on: its index in [`Panels::all`] and where in it in its units. The takeover in front first. While the button holds a list
/// of the page ([`Panels::holds_list`]), the page wherever the pointer is, off it and over the other parts too, in its units beyond its edges: the list goes on with the
/// pointer as on an iPhone, and is let go only by the button (Enzo, with his own hands: "if I drag it by keeping the mouse pressed, it abruptly stops").
/// A part on its way in is pressed where its window is seen ([`off_its_place`]), not where it is going: measured from where it rests, a press beside a
/// control's edge while a sheet slid in went to its neighbour, or to nothing (review of 2b8b3f69).
pub(super) fn hit(panels: &Panels, p: Pos2) -> Option<(usize, Pos2)> {
    let all: Vec<&Panel> = panels.all().collect();
    let on = |panel: &Panel| {
        let p = p - off_its_place(panel);
        let uv = (p - panel.placed.rect.min) / panel.placed.rect.size();
        (p, panel.to_logical([uv.x, uv.y]))
    };
    if panels.holds_list() {
        if let Some((i, page)) = all.iter().enumerate().next_back().filter(|(_, page)| page.zone == Zone::Takeover && page.shown) {
            return Some((i, on(page).1));
        }
    }
    (0..all.len()).rev().find_map(|i| {
        let panel = all[i];
        let (p, logical) = on(panel);
        (panel.shown && panel.placed.contains(p)).then_some((i, logical))
    })
}

/// How far the panel's window is from where it rests, as its spring has it, in the pixels its place is in: it comes from the menu's side. What places the
/// window and what reads the pointer on it both go by this.
pub(super) fn off_its_place(panel: &Panel) -> Vec2 {
    let Placed { rect, center, unit, .. } = panel.placed;
    // A sheet a press opened comes from the side of what was pressed, every part of it the same way; any other part from the menu's side.
    let way = match panel.appear.morph() {
        Some((morph, _)) => morph.way(),
        None => panel.zone.ring().map_or((rect.center() - center).normalized(), |ring| zones::polar(1.0, ring.middle())),
    };
    way * panel.outward() * unit
}

/// Where the panel's window goes (its top left corner, in the pixels `origin` is in) and its alpha as its spring has them ([`off_its_place`]).
pub(super) fn spot(panel: &Panel, origin: Pos2) -> (Zone, [i32; 2], u8) {
    let at = origin + panel.placed.rect.min.to_vec2() + off_its_place(panel);
    (panel.zone, [at.x.round() as i32, at.y.round() as i32], (panel.appear.alpha() * 255.0) as u8)
}

/// The app's click, computed on a thread at the start, so that the first press already has it.
pub(super) struct Clicks {
    output: orbiters_sound::Output,
    click: Arc<std::sync::OnceLock<Arc<orbiters_sound::Sound>>>,
    /// A 3D picture's timer: a tick each second, a last beat at zero.
    timer: super::pose_timer::CountdownSounds,
}

impl Clicks {
    pub(super) fn start() -> Self {
        let click = Arc::new(std::sync::OnceLock::new());
        let slot = click.clone();
        std::thread::Builder::new().name("orbit-click".into()).spawn(move || {
            use orbiters_sound::{render, sounds, RATE};
            let _ = slot.set(Arc::new(render(&sounds::ROCKER, RATE)));
        }).or_log("a thread could not be started");
        Self { output: orbiters_sound::Output::new(), click, timer: super::pose_timer::CountdownSounds::start() }
    }

    /// Each turn, with the service's countdown of a 3D picture.
    pub(super) fn countdown(&mut self, countdown: Option<u32>) {
        self.timer.hear(countdown, &self.output);
    }

    pub(super) fn play(&self) {
        if let Some(s) = self.click.get() {
            self.output.play(s);
        }
    }
}

/// The pointer over ours on the desktop: VRChat's own rounded dart arrowhead (pointing up-left, soft V-notch tail,
/// thin dark accent-tinted edge, soft outer glow, tip hotspot), filled with the accent chosen in Settings › Appearance.
pub(crate) mod arrow {
    use egui::{pos2, Color32, Pos2};

    /// Canonical design box side length (units). At 100 % DPI Windows renders at 32 px (`scale = 32 / BOX`),
    /// matching VRChat's ~25 px fill and ~31 px cursor with soft glow on screen.
    pub(crate) const BOX: f32 = 24.0;

    /// Tip hotspot in the 24-unit design box (outer apex of the rounded arrowhead tip).
    pub(crate) const TIP: Pos2 = pos2(2.0, 2.0);

    const TIP_CENTER: [f32; 2] = [4.0, 4.0];
    const WING_RIGHT: [f32; 2] = [19.6, 9.85];
    const WING_DOWN: [f32; 2] = [9.85, 19.6];
    const NOTCH_CENTER: [f32; 2] = [13.0, 13.0];
    const CORNER_RADIUS: f32 = 1.0;
    const NOTCH_BLEND: f32 = 1.6;
    const INNER_FEATHER: f32 = 0.28;
    const EDGE_WIDTH: f32 = 1.45;
    const GLOW_REACH: f32 = 1.45;

    #[inline]
    fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
        a[0] * b[0] + a[1] * b[1]
    }

    #[inline]
    fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
        [a[0] - b[0], a[1] - b[1]]
    }

    /// Signed distance to triangle `(p0, p1, p2)` (negative inside).
    #[inline]
    fn sd_triangle(p: [f32; 2], p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) -> f32 {
        let e0 = sub(p1, p0);
        let e1 = sub(p2, p1);
        let e2 = sub(p0, p2);
        let v0 = sub(p, p0);
        let v1 = sub(p, p1);
        let v2 = sub(p, p2);
        let t0 = (dot(v0, e0) / dot(e0, e0)).clamp(0.0, 1.0);
        let t1 = (dot(v1, e1) / dot(e1, e1)).clamp(0.0, 1.0);
        let t2 = (dot(v2, e2) / dot(e2, e2)).clamp(0.0, 1.0);
        let pq0 = [v0[0] - e0[0] * t0, v0[1] - e0[1] * t0];
        let pq1 = [v1[0] - e1[0] * t1, v1[1] - e1[1] * t1];
        let pq2 = [v2[0] - e2[0] * t2, v2[1] - e2[1] * t2];
        let s = if e0[0] * e2[1] - e0[1] * e2[0] >= 0.0 { 1.0 } else { -1.0 };
        let d0 = (dot(pq0, pq0), s * (v0[0] * e0[1] - v0[1] * e0[0]));
        let d1 = (dot(pq1, pq1), s * (v1[0] * e1[1] - v1[1] * e1[0]));
        let d2 = (dot(pq2, pq2), s * (v2[0] * e2[1] - v2[1] * e2[0]));
        let min_d2 = d0.0.min(d1.0).min(d2.0);
        let min_s = d0.1.min(d1.1).min(d2.1);
        -min_d2.sqrt() * if min_s >= 0.0 { 1.0 } else { -1.0 }
    }

    #[inline]
    fn smin(a: f32, b: f32, k: f32) -> f32 {
        let h = (k - (a - b).abs()).max(0.0) / k;
        a.min(b) - h * h * k * 0.25
    }

    #[inline]
    fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Signed distance to VRChat's rounded dart arrowhead fill in 24-unit design space (`<= 0` inside accent fill):
    /// union of the two symmetric wing triangles with straight outer sides and a smooth concave V-notch fillet.
    #[inline]
    fn sdf(p: [f32; 2]) -> f32 {
        let d_upper = sd_triangle(p, TIP_CENTER, WING_RIGHT, NOTCH_CENTER) - CORNER_RADIUS;
        let d_lower = sd_triangle(p, TIP_CENTER, NOTCH_CENTER, WING_DOWN) - CORNER_RADIUS;
        // Blend only around the back V-notch so the tip stays crisp and the two outer edges stay straight.
        let diag = (p[0] + p[1]) * 0.5;
        let k = NOTCH_BLEND * smoothstep(TIP_CENTER[0] + 4.5, NOTCH_CENTER[0], diag);
        if k > 1e-4 { smin(d_upper, d_lower, k) } else { d_upper.min(d_lower) }
    }

    /// The arrow in a square of `px` pixels at `scale` (`1.0`: the 24-unit box), RGBA premultiplied.
    /// Rendered via 4x4 supersampled analytical SDF for VRChat's exact dart silhouette, thin dark accent-tinted edge,
    /// and soft outer glow.
    pub(crate) fn picture(px: u32, scale: f32, colour: Color32) -> Vec<u8> {
        let n = px as usize;
        let mut out = vec![0u8; n * n * 4];
        let inv_scale = 1.0 / scale.max(0.01);
        let fill = [colour.r() as f32 / 255.0, colour.g() as f32 / 255.0, colour.b() as f32 / 255.0];
        // VRChat's dark edge is a deep tint of the cursor's own accent colour (~15% brightness), not flat black.
        let edge_rgb = [fill[0] * 0.15, fill[1] * 0.15, fill[2] * 0.15];
        let glow_rgb = [fill[0] * 0.12, fill[1] * 0.12, fill[2] * 0.12];
        const EDGE_OUTER_ALPHA: f32 = 0.88;
        const OFFSETS: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
        for y in 0..n {
            for x in 0..n {
                let mut acc = [0.0f32; 4];
                for &oy in &OFFSETS {
                    let uy = (y as f32 + oy) * inv_scale;
                    for &ox in &OFFSETS {
                        let ux = (x as f32 + ox) * inv_scale;
                        let d = sdf([ux, uy]);
                        if d <= -INNER_FEATHER {
                            acc[0] += fill[0];
                            acc[1] += fill[1];
                            acc[2] += fill[2];
                            acc[3] += 1.0;
                        } else if d <= INNER_FEATHER {
                            let t = smoothstep(-INNER_FEATHER, INNER_FEATHER, d);
                            let inv_t = 1.0 - t;
                            acc[0] += fill[0] * inv_t + edge_rgb[0] * t;
                            acc[1] += fill[1] * inv_t + edge_rgb[1] * t;
                            acc[2] += fill[2] * inv_t + edge_rgb[2] * t;
                            acc[3] += 1.0;
                        } else if d <= EDGE_WIDTH {
                            let t = ((d - INNER_FEATHER) / (EDGE_WIDTH - INNER_FEATHER)).clamp(0.0, 1.0);
                            let a = 1.0 - (1.0 - EDGE_OUTER_ALPHA) * t * t;
                            acc[0] += edge_rgb[0] * a;
                            acc[1] += edge_rgb[1] * a;
                            acc[2] += edge_rgb[2] * a;
                            acc[3] += a;
                        } else if d < EDGE_WIDTH + GLOW_REACH {
                            // Soft outer glow fading smoothly from the thin dark rim with no hard step.
                            let t = ((d - EDGE_WIDTH) / GLOW_REACH).clamp(0.0, 1.0);
                            let a = EDGE_OUTER_ALPHA * (1.0 - t).powf(2.4);
                            acc[0] += glow_rgb[0] * a;
                            acc[1] += glow_rgb[1] * a;
                            acc[2] += glow_rgb[2] * a;
                            acc[3] += a;
                        }
                    }
                }
                let inv = 1.0 / 16.0;
                let a = (acc[3] * inv).clamp(0.0, 1.0);
                let a8 = (a * 255.0).round() as u8;
                let ch = |v: f32| ((v * inv).clamp(0.0, a) * 255.0).round().min(a8 as f32) as u8;
                let idx = (y * n + x) * 4;
                out[idx] = ch(acc[0]);
                out[idx + 1] = ch(acc[1]);
                out[idx + 2] = ch(acc[2]);
                out[idx + 3] = a8;
            }
        }
        out
    }
}


/// Our menu while VRChat's window loses the keyboard and gets it back (batch 1202, Enzo: "When unfocusing and then coming back to the vrchat desktop window, the
/// menu overlay closes"). Why it closed: with another window in front VRChat stops sending new frames of its window (it is covered, or it slows down in the
/// background), so the watcher ([`super::detect::Watcher`]) saw no frame for [`super::detect::NO_FRAME`] and let the menu go; and coming back is no key, so
/// nothing looked again, and ours stayed closed over VRChat's open Quick Menu while the menu mismatch corner (always there) stayed. Now, while another window
/// has the keyboard, ours stay exactly as they were (page, scroll, what was chosen: nothing of them is let go), lying right above VRChat's window and under
/// the window in front (REQUEST15 item 1), and the watcher is not believed: no frame is no news. With the keyboard back, a look runs at once, as after a key,
/// and ours stay as they were while it does; VRChat's menu seen again, the watcher leads again; not seen within [`super::detect::LOOK_AFTER_KEY`] (VRChat
/// closed it meanwhile), ours close. A key pressed then is the person's own: the watcher decides at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Refocus {
    /// VRChat's window has the keyboard: the watcher says what shows.
    #[default]
    Live,
    /// Another window has the keyboard while `menu` was up.
    Away { menu: Around },
    /// The keyboard came back: looking whether `menu` is still up, until then.
    Back { menu: Around, until: std::time::Instant },
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Refocus {
    /// A turn: whether VRChat has the keyboard, whether a key of its menus was pressed this turn, what the watcher sees and what ours would follow from it.
    /// Returns what ours follow now, and whether a look should start now ([`super::detect::Watcher::refocused`]).
    pub(crate) fn turn(&mut self, keyboard: bool, key: bool, seen: super::detect::Seen, open: Option<Around>, now: std::time::Instant) -> (Option<Around>, bool) {
        use super::detect::Seen;
        let held = |menu: Around| matches!(menu, Around::QuickMenu | Around::Wheel);
        match *self {
            Refocus::Live => {
                if !keyboard {
                    if let Some(menu) = open.filter(|m| held(*m)) {
                        *self = Refocus::Away { menu };
                    }
                }
                (open, false)
            }
            Refocus::Away { menu } => {
                if keyboard {
                    *self = Refocus::Back { menu, until: now + super::detect::LOOK_AFTER_KEY };
                    return (Some(menu), true);
                }
                // What frames still come may show the other menu: that one, then.
                match (seen, open) {
                    (Seen::Open(other), Some(o)) if other != menu && o == other => {
                        *self = Refocus::Away { menu: other };
                        (Some(other), false)
                    }
                    _ => (Some(menu), false),
                }
            }
            Refocus::Back { menu, until } => {
                if !keyboard {
                    *self = Refocus::Away { menu };
                    return (Some(menu), false);
                }
                if key || matches!(seen, Seen::Open(_)) || now >= until {
                    *self = Refocus::Live;
                    return (open, false);
                }
                (Some(menu), false)
            }
        }
    }
}

/// Left Alt's pointer over VRChat's wheel, turn by turn (batch 1206). Enzo, on the desktop: "when I'm in the wheel menu and I press Alt to control the
/// overlay, after a few seconds, the cursor disappears like I released the key even though I'm still pressing it." It used to need VRChat's window in front
/// on every turn; his log of that afternoon has the keyboard leaving VRChat with the wheel up (`desk: keyboard false, ours Live -> Away { menu: Wheel }`,
/// 13:59:44 and 14:00:07 UTC), and the turn it did, the pointer stopped, Alt held or not. Now it starts as before (Alt held with VRChat in front and its
/// wheel open), then lasts as long as Left Alt is held and the wheel is ours to follow, whoever is in front meanwhile. It ends with Alt let go, the wheel
/// gone, or a key that changes windows pressed during the hold (Tab or Esc with Alt, a Windows key): that window is the person's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AltPointer {
    on: bool,
    /// A key that changes windows was pressed during this hold: nothing more until Alt is let go.
    switched: bool,
}

/// What a turn of [`AltPointer`] knows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AltTurn {
    /// Left Alt is down.
    pub(crate) alt: bool,
    /// VRChat (or a window of ours) is in front.
    pub(crate) keyboard: bool,
    /// Ours follow VRChat's wheel.
    pub(crate) wheel: bool,
    /// A page of ours is up over the wheel: it keeps the pointer with no key held, while VRChat is in front.
    pub(crate) sheet_on_wheel: bool,
    /// Tab, Esc or a Windows key is down.
    pub(crate) switching: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl AltPointer {
    /// Whether the pointer is wanted this turn.
    pub(crate) fn turn(&mut self, t: AltTurn) -> bool {
        if !t.wheel {
            *self = Self::default();
            return false;
        }
        if !t.alt {
            self.switched = false;
        } else if self.on && t.switching {
            self.switched = true;
        }
        self.on = t.alt && !self.switched && (self.on || t.keyboard);
        self.on || (t.sheet_on_wheel && t.keyboard)
    }

    /// Alt's hold has the pointer now: the hook keeps the mouse from the game whoever is in front for a moment.
    pub(crate) fn holds(&self) -> bool {
        self.on
    }
}

#[cfg(test)]
mod refocus_tests {
    use super::*;
    use crate::overlay::orbit::detect::{Seen, Watcher, LOOK_AFTER_KEY};
    use std::time::{Duration, Instant};

    /// Focus lost with the Quick Menu up, frames stopping, focus back with VRChat's menu still there: ours never close, and come back to the watcher once it
    /// sees the menu again. Faked focus events and frames: no window.
    #[test]
    fn the_menu_stays_through_a_focus_loss_and_comes_back_as_it_was() {
        let start = Instant::now();
        let mut watcher = Watcher::default();
        let mut refocus = Refocus::default();
        // The Quick Menu opened with Esc: two frames show it.
        watcher.pressed(super::super::detect::MenuKey::Esc, start);
        watcher.frame(Some(Around::QuickMenu), start + Duration::from_millis(10));
        let seen = watcher.frame(Some(Around::QuickMenu), start + Duration::from_millis(20));
        assert_eq!(seen, Seen::Open(Around::QuickMenu));
        let follow = |seen: Seen| match seen {
            Seen::Open(m) => Some(m),
            _ => None,
        };
        let mut at = start + Duration::from_millis(30);
        assert_eq!(refocus.turn(true, false, seen, follow(seen), at), (Some(Around::QuickMenu), false));
        // Another window in front: no frame comes; the watcher gives up after NO_FRAME, ours do not.
        for _ in 0..40 {
            at += Duration::from_millis(50);
            let seen = watcher.tick(at);
            assert_eq!(refocus.turn(false, false, seen, follow(seen), at).0, Some(Around::QuickMenu), "kept while away");
        }
        assert_eq!(watcher.seen(), Seen::Resting, "the watcher let it go: no frames");
        // VRChat's window in front again: a look starts, ours stay meanwhile.
        at += Duration::from_millis(50);
        let (open, look) = refocus.turn(true, false, watcher.seen(), None, at);
        assert_eq!((open, look), (Some(Around::QuickMenu), true));
        watcher.refocused(at);
        assert!(watcher.wants_frames(), "the capture runs again");
        at += Duration::from_millis(20);
        let seen = watcher.frame(Some(Around::QuickMenu), at);
        assert_eq!(refocus.turn(true, false, seen, follow(seen), at).0, Some(Around::QuickMenu), "still as it was while looking");
        at += Duration::from_millis(20);
        let seen = watcher.frame(Some(Around::QuickMenu), at);
        assert_eq!(seen, Seen::Open(Around::QuickMenu));
        assert_eq!(refocus.turn(true, false, seen, follow(seen), at), (Some(Around::QuickMenu), false));
        assert_eq!(refocus, Refocus::Live, "the watcher leads again");
    }

    /// VRChat's menu gone by the time the window is back (closed meanwhile): ours close once the look found nothing, not before.
    #[test]
    fn a_menu_closed_meanwhile_closes_ours_after_the_look() {
        let at = Instant::now();
        let mut refocus = Refocus::Away { menu: Around::Wheel };
        assert_eq!(refocus.turn(true, false, Seen::Resting, None, at), (Some(Around::Wheel), true));
        assert_eq!(refocus.turn(true, false, Seen::Looking, None, at + LOOK_AFTER_KEY / 2).0, Some(Around::Wheel));
        assert_eq!(refocus.turn(true, false, Seen::Resting, None, at + LOOK_AFTER_KEY), (None, false));
        assert_eq!(refocus, Refocus::Live);
    }

    /// A key pressed after coming back is the person's own: the watcher decides at once (Esc closing the menu closes ours).
    #[test]
    fn a_key_after_coming_back_is_followed_at_once() {
        let at = Instant::now();
        let mut refocus = Refocus::Back { menu: Around::QuickMenu, until: at + LOOK_AFTER_KEY };
        assert_eq!(refocus.turn(true, true, Seen::Looking, None, at), (None, false));
        // Losing the keyboard again while looking: away again, kept.
        let mut refocus = Refocus::Back { menu: Around::QuickMenu, until: at + LOOK_AFTER_KEY };
        assert_eq!(refocus.turn(false, false, Seen::Resting, None, at).0, Some(Around::QuickMenu));
        assert_eq!(refocus, Refocus::Away { menu: Around::QuickMenu });
        // Nothing up when the keyboard went: nothing kept.
        let mut refocus = Refocus::Live;
        assert_eq!(refocus.turn(false, false, Seen::Resting, None, at), (None, false));
        assert_eq!(refocus, Refocus::Live);
    }
}

#[cfg(test)]
mod alt_pointer_tests {
    use super::{AltPointer, AltTurn};

    /// Batch 1206: Left Alt held over VRChat's wheel keeps the pointer for as long as it is held, a minute of turns at 120 a second, with VRChat's window
    /// leaving the front now and then as his log has it; let go, it goes that very turn. Alt pressed while another program is in front starts nothing; Alt+Tab
    /// (or Esc, or a Windows key) during the hold gives the mouse back until Alt is let go; the wheel gone ends it.
    #[test]
    fn left_alt_held_keeps_the_pointer_for_any_duration() {
        let wheel = |alt: bool, keyboard: bool| AltTurn { alt, keyboard, wheel: true, sheet_on_wheel: false, switching: false };
        let mut pointer = AltPointer::default();
        assert!(!pointer.turn(wheel(false, true)), "no key, no pointer");
        assert!(pointer.turn(wheel(true, true)), "Alt held with VRChat in front");
        for turn in 0..120 * 60 {
            // Every few seconds another window comes in front for a while (8 s in his log), and goes.
            let front = (turn / 600) % 2 == 0 || turn % 600 > 480;
            assert!(pointer.turn(wheel(true, front)), "turn {turn}: Alt still held, VRChat in front {front}");
        }
        assert!(!pointer.turn(wheel(false, false)), "let go: gone at once");
        assert!(!pointer.turn(wheel(true, false)), "Alt pressed with another program in front is that program's");
        assert!(!pointer.turn(wheel(false, true)));
        assert!(pointer.turn(wheel(true, true)));
        assert!(!pointer.turn(AltTurn { switching: true, ..wheel(true, true) }), "Alt+Tab: the mouse is the switcher's");
        assert!(!pointer.turn(wheel(true, false)), "until Alt is let go");
        assert!(!pointer.turn(wheel(true, true)), "even with VRChat in front again");
        assert!(!pointer.turn(wheel(false, true)));
        assert!(pointer.turn(wheel(true, true)), "a new hold");
        assert!(!pointer.turn(AltTurn { wheel: false, ..wheel(true, true) }), "the wheel gone ends it");
        assert!(pointer.turn(wheel(true, true)), "the wheel back with Alt held and VRChat in front: a new start");
        // A page over the wheel keeps it with no key, only while VRChat is in front.
        let mut pointer = AltPointer::default();
        assert!(pointer.turn(AltTurn { sheet_on_wheel: true, ..wheel(false, true) }));
        assert!(!pointer.turn(AltTurn { sheet_on_wheel: true, ..wheel(false, false) }));
        assert!(!pointer.holds());
    }

    #[test]
    fn vrchat_style_cursor_matches_accent_outline_and_premultiplied_invariants() {
        let pink = egui::Color32::from_rgb(237, 145, 190);
        let green = egui::Color32::from_rgb(100, 222, 195);
        let a = super::arrow::picture(32, 32.0 / super::arrow::BOX, pink);
        let b = super::arrow::picture(32, 32.0 / super::arrow::BOX, green);
        let at = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
        };
        // Premultiplied alpha invariant holds for every pixel.
        for p in a.chunks_exact(4).chain(b.chunks_exact(4)) {
            assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3], "premultiplied invariant violated: {p:?}");
        }
        // Center body & both wings carry the exact chosen accent color.
        assert_eq!(at(&a, 14, 14), [237, 145, 190, 255]);
        assert_eq!(at(&b, 14, 14), [100, 222, 195, 255]);
        assert_eq!(at(&a, 20, 12), [237, 145, 190, 255], "right wing filled");
        assert_eq!(at(&a, 12, 20), [237, 145, 190, 255], "down wing filled");
        // Tip area has dark accent-tinted edge at the apex and transparent outside corners / behind concave tail.
        let tip_px = at(&a, 3, 3);
        assert!(tip_px[3] > 160 && tip_px[0] < 60, "dark tinted edge near tip: {tip_px:?}");
        // Edge is tinted by the accent rather than flat black (pink's edge is redder than green's).
        let pink_edge = at(&a, 3, 3);
        let green_edge = at(&b, 3, 3);
        assert!(pink_edge[0] > green_edge[0] && green_edge[1] > pink_edge[1], "accent-tinted rim: pink={pink_edge:?} green={green_edge:?}");
        for (x, y) in [(25, 25), (31, 0), (0, 31), (31, 31)] {
            assert_eq!(at(&a, x, y)[3], 0, "transparent outside at {x},{y}");
        }
    }

    #[test]
    fn idle_eviction_fires_once_and_resets_when_active() {
        use super::{IdleEviction, IDLE_EVICT};
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut idle = IdleEviction::default();
        assert!(!idle.closed(t0));
        assert!(!idle.closed(t0 + Duration::from_secs(19)));
        assert!(idle.closed(t0 + IDLE_EVICT), "fires once after 20 s");
        assert!(!idle.closed(t0 + Duration::from_secs(60)), "does not re-fire while still closed");

        idle.active();
        let t1 = t0 + Duration::from_secs(70);
        assert!(!idle.closed(t1), "reopening starts it again");
        assert!(idle.closed(t1 + IDLE_EVICT));
    }
}
