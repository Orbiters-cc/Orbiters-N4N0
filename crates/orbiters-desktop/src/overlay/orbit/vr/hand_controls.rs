//! The hand player's controls in a headset (batch 1214): a bar over the bottom of the screen while a laser is on it. The
//! timeline across its top; under it play or pause, stop and the time on the left; the sound, N4N0's YouTube page (batch
//! 1216: the standalone menu the wrist opens, on its YouTube page), the world's video or ours, smaller, larger and close on
//! the right. Each round button says its name over it while pointed.
//!
//! On someone else's screen followed (batch 1214, step 4) the bar keeps the timeline as it stands, the sound and a way to
//! stop watching: what plays is its owner's to choose.

use super::super::panels::look::{self, Tiles as _};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Stroke};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};
use crate::overlay::floating::laser::Laser;
use crate::overlay::floating::space::{self, Quad};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use std::time::{Duration, Instant};

/// The bar's picture, in its own pixels.
pub const PX: [u32; 2] = [1024, 168];

/// What a press on the bar does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// To this share of the video.
    Seek(f32),
    PlayPause,
    Stop,
    /// The world's video on the screen (it stops ours), or ours again.
    Mode,
    Smaller,
    Larger,
    Mute,
    /// The sound to this level (0 to 1).
    Volume(f32),
    Close,
    /// N4N0's YouTube page, in the standalone menu fixed in the play space (as the wrist's N4N0 button opens it).
    YouTube,
}

/// What the bar shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shows {
    pub position_s: f64,
    pub duration_s: f64,
    pub live: bool,
    pub playing: bool,
    /// Our own video on the screen (mode B); the world's otherwise.
    pub mine: bool,
    /// The sound slider's place, 0 to 1 (the gain is its square: `volume_of_slider`).
    pub volume: f32,
    pub muted: bool,
    pub can_smaller: bool,
    pub can_larger: bool,
    /// Someone else's video followed: only the sound and stopping work.
    pub viewer: bool,
    /// On the world's video, the avatar's screen says the world shares no picture with it (batch 1216).
    pub no_world_picture: bool,
    /// The control a laser is on.
    pub pointed: Option<ControlAt>,
    pub pressed: bool,
}

/// A control as a place on the bar (the timeline and the slider as a whole, whatever share is pointed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAt {
    Timeline,
    PlayPause,
    Stop,
    Mode,
    Smaller,
    Larger,
    Mute,
    Volume,
    Close,
    YouTube,
}

const TIMELINE: Rect = Rect { min: egui::Pos2 { x: 28.0, y: 18.0 }, max: egui::Pos2 { x: 996.0, y: 52.0 } };
const ROW_Y: f32 = 112.0;
const ROUND: f32 = 64.0;
const SLIDER: Rect = Rect { min: egui::Pos2 { x: 520.0, y: 96.0 }, max: egui::Pos2 { x: 628.0, y: 128.0 } };

fn round_at(x: f32) -> Rect {
    Rect::from_center_size(pos2(x, ROW_Y), vec2(ROUND, ROUND))
}

/// The round buttons and where their centres are.
fn rounds() -> [(ControlAt, f32); 8] {
    [
        (ControlAt::PlayPause, 64.0),
        (ControlAt::Stop, 140.0),
        (ControlAt::Mute, 482.0),
        (ControlAt::YouTube, 676.0),
        (ControlAt::Mode, 750.0),
        (ControlAt::Smaller, 824.0),
        (ControlAt::Larger, 898.0),
        (ControlAt::Close, 972.0),
    ]
}

/// What is at `uv` (0 to 1 over the bar), and the share along it for the timeline and the slider.
pub fn at(uv: [f32; 2]) -> Option<(ControlAt, f32)> {
    let p = pos2(uv[0] * PX[0] as f32, uv[1] * PX[1] as f32);
    if TIMELINE.expand2(vec2(0.0, 14.0)).contains(p) {
        return Some((ControlAt::Timeline, ((p.x - TIMELINE.left()) / TIMELINE.width()).clamp(0.0, 1.0)));
    }
    if SLIDER.expand2(vec2(8.0, 16.0)).contains(p) {
        return Some((ControlAt::Volume, ((p.x - SLIDER.left()) / SLIDER.width()).clamp(0.0, 1.0)));
    }
    rounds().into_iter().find(|(_, x)| round_at(*x).expand(6.0).contains(p)).map(|(c, _)| (c, 0.0))
}

/// The press `at` gives, as the bar shows `shows` (a disabled one gives nothing).
pub fn control(at: (ControlAt, f32), shows: &Shows) -> Option<Control> {
    if shows.viewer {
        return match at.0 {
            ControlAt::Mute => Some(Control::Mute),
            ControlAt::Volume => Some(Control::Volume(at.1)),
            ControlAt::Close => Some(Control::Close),
            _ => None,
        };
    }
    Some(match at.0 {
        ControlAt::Timeline if shows.mine && !shows.live && shows.duration_s > 0.0 => Control::Seek(at.1),
        ControlAt::Timeline => return None,
        ControlAt::PlayPause if shows.mine => Control::PlayPause,
        ControlAt::Stop if shows.mine => Control::Stop,
        ControlAt::PlayPause | ControlAt::Stop => return None,
        ControlAt::Mode => Control::Mode,
        ControlAt::Smaller if shows.can_smaller => Control::Smaller,
        ControlAt::Larger if shows.can_larger => Control::Larger,
        ControlAt::Smaller | ControlAt::Larger => return None,
        ControlAt::Mute if shows.mine => Control::Mute,
        ControlAt::Volume if shows.mine => Control::Volume(at.1),
        ControlAt::Mute | ControlAt::Volume => return None,
        ControlAt::Close => Control::Close,
        ControlAt::YouTube => Control::YouTube,
    })
}

fn clock(s: f64) -> String {
    orbiters_n4n0_core::menu::clock(s.max(0.0) as u64)
}

/// Paints the bar.
pub fn paint(p: &Painter, shows: &Shows) {
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(PX[0] as f32, PX[1] as f32));
    p.tile_filled(whole, look::radius(22.0), Color32::from_black_alpha(205));
    let pointed = shows.pointed;
    // The timeline.
    let can_seek = shows.mine && !shows.viewer && !shows.live && shows.duration_s > 0.0;
    let bar = Rect::from_center_size(TIMELINE.center(), vec2(TIMELINE.width(), if pointed == Some(ControlAt::Timeline) { 12.0 } else { 8.0 }));
    p.rect_filled(bar, 6.0, Color32::from_white_alpha(40));
    if shows.mine && shows.duration_s > 0.0 && !shows.live {
        let share = (shows.position_s / shows.duration_s).clamp(0.0, 1.0) as f32;
        let done = Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * share, bar.max.y));
        p.rect_filled(done, 6.0, look::accent());
        if can_seek {
            p.circle_filled(pos2(done.right(), bar.center().y), if pointed == Some(ControlAt::Timeline) { 11.0 } else { 8.0 }, Color32::WHITE);
        }
    }
    // The time, or what plays instead.
    let time = if !shows.mine && shows.no_world_picture {
        tr("No picture from the world").to_string()
    } else if !shows.mine {
        tr("The world's video").to_string()
    } else if shows.live {
        tr("Live").to_string()
    } else {
        format!("{} / {}", clock(shows.position_s), clock(shows.duration_s))
    };
    // Up to the sound's button (long words shrink to fit).
    let left = if shows.viewer { 40.0 } else { 186.0 };
    let (time, font) = super::super::panels::fitted(p, &time, 22.0, weight::SEMIBOLD, 482.0 - ROUND / 2.0 - 12.0 - left, 15.0);
    let ink = if shows.no_world_picture && !shows.mine { theme::WARN } else { look::label() };
    p.text(pos2(left, ROW_Y), Align2::LEFT_CENTER, time, font, ink);
    // The sound's slider.
    let on = shows.mine && !shows.muted;
    p.rect_filled(Rect::from_center_size(SLIDER.center(), vec2(SLIDER.width(), 6.0)), 3.0, Color32::from_white_alpha(40));
    if on {
        let x = SLIDER.left() + SLIDER.width() * shows.volume.clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_max(pos2(SLIDER.left(), SLIDER.center().y - 3.0), pos2(x, SLIDER.center().y + 3.0)), 3.0, look::label());
        p.circle_filled(pos2(x, SLIDER.center().y), if pointed == Some(ControlAt::Volume) { 11.0 } else { 8.0 }, Color32::WHITE);
    }
    for (c, x) in rounds() {
        if shows.viewer && !matches!(c, ControlAt::Mute | ControlAt::Close) {
            continue;
        }
        let (glyph, name, can) = match c {
            ControlAt::PlayPause if shows.playing => (icons::PAUSE, tr("Pause"), shows.mine),
            ControlAt::PlayPause => (icons::PLAY, tr("Play"), shows.mine),
            ControlAt::Stop => (icons::SQUARE, tr("Stop"), shows.mine),
            ControlAt::Mute if shows.muted => (icons::SPEAKER_X, tr("Sound on"), shows.mine),
            ControlAt::Mute => (if shows.volume < 0.4 { icons::SPEAKER_LOW } else { icons::SPEAKER_HIGH }, tr("Sound off"), shows.mine),
            ControlAt::Mode if shows.mine => (icons::GLOBE, tr("Show the world's video"), true),
            ControlAt::Mode => (icons::MONITOR_PLAY, tr("Play your video again"), true),
            ControlAt::Smaller => (icons::CORNERS_IN, tr("Smaller"), shows.can_smaller),
            ControlAt::Larger => (icons::CORNERS_OUT, tr("Larger"), shows.can_larger),
            ControlAt::Close if shows.viewer => (icons::X, tr("Stop watching"), true),
            ControlAt::Close => (icons::X, tr("Close"), true),
            ControlAt::YouTube => (icons::YOUTUBE_LOGO, tr("Find a video on YouTube"), true),
            ControlAt::Timeline | ControlAt::Volume => continue,
        };
        let hovered = pointed == Some(c);
        round(p, round_at(x), glyph, can, hovered, hovered && shows.pressed, name, c == ControlAt::PlayPause);
    }
}

#[allow(clippy::too_many_arguments)]
fn round(p: &Painter, rect: Rect, glyph: &str, can: bool, hovered: bool, pressed: bool, name: &str, ring: bool) {
    let c = rect.center();
    let fill = if !can {
        Color32::from_white_alpha(10)
    } else if pressed {
        look::tile_down()
    } else if hovered {
        theme::alpha(look::accent(), 0.3)
    } else {
        look::tile()
    };
    p.circle_filled(c, rect.width() / 2.0, fill);
    if ring && can {
        p.circle_stroke(c, rect.width() / 2.0 - 1.0, Stroke::new(2.0, look::accent()));
    }
    let ink = if can { look::label() } else { theme::alpha(look::label(), 0.35) };
    widgets::icon(p, c, glyph, 30.0, ink);
    if hovered && can {
        // Its name on a dark tag at the bar's top, over the timeline (the bar is the picture's whole height).
        let font = look::font(19.0, weight::SEMIBOLD);
        let wide = p.layout_no_wrap(name.to_string(), font.clone(), Color32::WHITE).size().x + 24.0;
        let x = (c.x - wide / 2.0).clamp(8.0, PX[0] as f32 - 8.0 - wide);
        let tag = Rect::from_min_size(pos2(x, rect.top() - 46.0), vec2(wide, 34.0));
        p.tile_filled(tag, look::radius(9.0), Color32::from_black_alpha(240));
        p.text(tag.center(), Align2::CENTER_CENTER, name, font, look::label());
    }
}

/// The message over the avatar's screen when it is on the world's video and the world shares no picture with it, in its
/// The message shown on our screen in place of the world's video when the world shares no picture with avatars, in its
/// own pixels (16:9, as the screen).
pub const MESSAGE_PX: [u32; 2] = [1024, 576];

/// Paints that message: what is the matter and what to do. `played`: the world's player did play something here (VRChat's
/// log named a video), so it has one that does not share its picture; otherwise nothing plays there, or there is none.
pub fn paint_no_world_picture(p: &Painter, played: bool) {
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(MESSAGE_PX[0] as f32, MESSAGE_PX[1] as f32));
    p.rect_filled(whole, 0.0, Color32::from_rgb(14, 17, 23));
    // Everything above the bar's place (it covers the bottom 168 of 576 while a laser is on the screen).
    let c = whole.center();
    widgets::icon(p, pos2(c.x, 92.0), icons::MONITOR_PLAY, 84.0, theme::WARN);
    let width = whole.width() - 160.0;
    let title = if played { tr("This world's video can't show on your screen") } else { tr("No video from this world to show") };
    let (title, font) = super::super::panels::fitted(p, title, 38.0, weight::SEMIBOLD, width, 24.0);
    p.text(pos2(c.x, 182.0), Align2::CENTER_CENTER, title, font, look::label());
    let body = if played {
        tr("Its video player doesn't share its picture with avatars. Play the video from N4N0's YouTube page instead: it plays here for you and for everyone near you with N4N0.")
    } else {
        tr("Nothing is playing in this world's video player, or the world has none. Find a video on N4N0's YouTube page to play it here.")
    };
    let mut job = egui::text::LayoutJob::simple(body.to_string(), look::font(25.0, weight::REGULAR), look::muted(), width);
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    p.galley(pos2(c.x, 218.0), galley, look::muted());
    // The YouTube mark and the hint, centred together.
    let hint = tr("Point at the screen: YouTube is on its controls.");
    let (hint, font) = super::super::panels::fitted(p, hint, 24.0, weight::SEMIBOLD, width - 40.0, 17.0);
    let text_w = p.layout_no_wrap(hint.clone(), font.clone(), look::label()).size().x;
    let left = c.x - (28.0 + 10.0 + text_w) / 2.0;
    widgets::icon(p, pos2(left + 14.0, 366.0), icons::YOUTUBE_LOGO, 28.0, look::accent());
    p.text(pos2(left + 38.0, 366.0), Align2::LEFT_CENTER, hint, font, look::label());
}

/// The controls stay this long after the laser left the screen.
const LINGER: Duration = Duration::from_millis(1800);
/// How long a press of the VR sandbox's inlet keeps them up.
const SANDBOX_SHOWS: Duration = Duration::from_secs(12);
/// They are painted again at most this often while nothing on them changes but the time.
const PAINT_EVERY: Duration = Duration::from_millis(200);

/// The bar as an overlay of its own over a screen: it shows while a laser is on the screen, and a trigger on it is its own,
/// not VRChat's.
pub(super) struct Bar {
    slot: &'static str,
    sort_order: u32,
    bar: Option<(vr::OverlayHandle, crate::overlay::Canvas)>,
    until: Option<Instant>,
    painted: Option<(Shows, Instant)>,
    visible: bool,
    triggers_was: [bool; 2],
}

impl Bar {
    /// `slot`: its overlay's name among this process's (after the key).
    pub(super) fn new(slot: &'static str, sort_order: u32) -> Self {
        Self { slot, sort_order, bar: None, until: None, painted: None, visible: false, triggers_was: [false; 2] }
    }

    pub(super) fn hide(&mut self, overlay: &vr::Overlay) {
        if let Some((h, _)) = self.bar.as_ref().filter(|_| self.visible) {
            let _ = overlay.hide(*h);
        }
        self.visible = false;
    }

    /// Shown now, as if a laser stayed on the screen for a while (the VR sandbox's press inlet: long enough for its picture).
    pub(super) fn show_now(&mut self) {
        self.until = Some(Instant::now() + SANDBOX_SHOWS);
    }

    /// Gone until a laser comes on the screen again.
    pub(super) fn forget(&mut self, overlay: &vr::Overlay) {
        self.until = None;
        self.hide(overlay);
    }

    pub(super) fn destroy(&self, overlay: &vr::Overlay) {
        if let Some((h, _)) = &self.bar {
            let _ = overlay.destroy(*h);
        }
    }

    /// A turn over the screen `placed` (`None`: not shown, or Orbiters' menus are up and theirs are the lasers), `width` by
    /// `height` meters, showing `shows`: the control pressed, and the lasers to draw.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, placed: Option<Matrix34>, width: f32, height: f32, mut shows: Shows, poses: &[vr::Pose; vr::MAX_DEVICES], devices: [Option<u32>; 2]) -> (Option<Control>, [Option<Laser>; 2]) {
        let Some(placed) = placed else {
            cx.actions.set_player_block([false; 2]);
            self.hide(cx.overlay);
            return (None, [None, None]);
        };
        let screen = Quad { transform: placed, width, height };
        let bar_h = width * PX[1] as f32 / PX[0] as f32;
        // Over the bottom of the screen, a little in front of it.
        let bar_pose = space::offset(&placed, [0.0, -height / 2.0 + bar_h / 2.0, 0.004]);
        let bar = Quad { transform: bar_pose, width, height: bar_h };
        let lasers = cx.actions.lasers(cx.steamvr, 0.0);
        let now = Instant::now();
        let mut on_bar: [Option<(ControlAt, f32)>; 2] = [None; 2];
        let mut ends: [Option<(space::V3, Matrix34)>; 2] = [None; 2];
        for hand in 0..2 {
            let Some(tip) = lasers[hand] else { continue };
            let (origin, direction) = space::ray(&tip);
            let shown = self.until.is_some_and(|t| t > now);
            let in_view = |hit: &space::Hit| poses[0].pose_is_valid && crate::overlay::actions::hit_in_view(cx.steamvr, &poses[0].device_to_absolute, hit.point);
            if let Some(hit) = bar.hit(origin, direction, 0.0).filter(|hit| shown && in_view(hit)) {
                on_bar[hand] = at(hit.uv);
                ends[hand] = Some((hit.point, bar_pose));
                self.until = Some(now + LINGER);
            } else if let Some(hit) = screen.hit(origin, direction, 0.0).filter(in_view) {
                ends[hand] = Some((hit.point, placed));
                self.until = Some(now + LINGER);
            }
        }
        let shown = self.until.is_some_and(|t| t > now);
        let triggers = cx.actions.orbit_triggers(cx.steamvr, cx.actions.blocked_active());
        shows.pointed = on_bar.iter().flatten().next().map(|(c, _)| *c);
        shows.pressed = (0..2).any(|h| on_bar[h].is_some() && triggers[h]);
        let mut pressed = None;
        for h in 0..2 {
            if self.visible && triggers[h] && !self.triggers_was[h] && cx.actions.blocked_active()[h] {
                pressed = pressed.or(on_bar[h].and_then(|at| control(at, &shows)));
            }
        }
        self.triggers_was = triggers;
        if !shown {
            cx.actions.set_player_block([false; 2]);
            self.hide(cx.overlay);
            return (None, [None, None]);
        }
        if self.bar.is_none() {
            let Ok(h) = crate::overlay::slots::create(cx.overlay, &format!("{key}.{}", self.slot), "Orbiters hand player's controls") else { return (None, [None, None]) }; // i18n: not shown (a name for SteamVR)
            let _ = cx.overlay.set_flag(h, overlay_flag::IS_PREMULTIPLIED, true);
            let _ = cx.overlay.set_sort_order(h, self.sort_order);
            self.bar = Some((h, crate::overlay::Canvas::new(PX[0], PX[1])));
        }
        let Some((bar_handle, canvas)) = self.bar.as_mut() else { return (None, [None, None]) };
        if cx.overlay.set_width_in_meters(*bar_handle, width).is_err() || cx.overlay.set_transform_absolute(*bar_handle, &bar_pose).is_err() {
            self.hide(cx.overlay);
            return (None, [None, None]);
        }
        // Painted when what it shows changed, the time at most five times a second.
        shows.position_s = (shows.position_s * 5.0).floor() / 5.0;
        let due = match &self.painted {
            Some((was, at)) => *was != shows && (was.position_s == shows.position_s || at.elapsed() >= PAINT_EVERY),
            None => true,
        };
        if due {
            let pixels = canvas.paint(0.0, |p| paint(p, &shows)).to_vec();
            cx.presenter.show(cx.overlay, *bar_handle, &pixels, PX[0], PX[1]);
            self.painted = Some((shows, now));
        }
        if !self.visible {
            self.visible = cx.overlay.show(*bar_handle).is_ok();
        }
        // A predicted rectangle alone must never take a trigger from the game.
        if !self.visible {
            return (None, [None, None]);
        }
        // A squeeze already in the game stays there when its laser crosses the bar.
        let active = cx.actions.blocked_active();
        cx.actions.set_player_block(std::array::from_fn(|h| on_bar[h].is_some() && (!triggers[h] || active[h])));
        let head = poses[0].device_to_absolute;
        let lasers = std::array::from_fn(|h| {
            let ((end, surface), device) = ends[h].zip(devices[h])?;
            Some(Laser { device, grip: poses[device as usize].device_to_absolute, tip: lasers[h]?, eyes: space::position(&head), end, surface, pressed: triggers[h] })
        });
        (pressed, lasers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uv(x: f32, y: f32) -> [f32; 2] {
        [x / PX[0] as f32, y / PX[1] as f32]
    }

    #[test]
    fn each_place_on_the_bar_is_its_control() {
        let mine = Shows { mine: true, duration_s: 100.0, can_smaller: true, can_larger: true, volume: 0.5, ..Default::default() };
        assert_eq!(control(at(uv(512.0, 35.0)).unwrap(), &mine), Some(Control::Seek((512.0 - 28.0) / 968.0)));
        assert_eq!(control(at(uv(64.0, 112.0)).unwrap(), &mine), Some(Control::PlayPause));
        assert_eq!(control(at(uv(140.0, 112.0)).unwrap(), &mine), Some(Control::Stop));
        assert_eq!(control(at(uv(482.0, 112.0)).unwrap(), &mine), Some(Control::Mute));
        assert_eq!(control(at(uv(574.0, 112.0)).unwrap(), &mine), Some(Control::Volume(0.5)));
        assert_eq!(control(at(uv(676.0, 112.0)).unwrap(), &mine), Some(Control::YouTube));
        assert_eq!(control(at(uv(750.0, 112.0)).unwrap(), &mine), Some(Control::Mode));
        assert_eq!(control(at(uv(824.0, 112.0)).unwrap(), &mine), Some(Control::Smaller));
        assert_eq!(control(at(uv(898.0, 112.0)).unwrap(), &mine), Some(Control::Larger));
        assert_eq!(control(at(uv(972.0, 112.0)).unwrap(), &mine), Some(Control::Close));
        assert_eq!(at(uv(330.0, 150.0)), None, "the time is no control");
    }

    #[test]
    fn on_a_screen_followed_only_the_sound_and_stopping_work() {
        let viewer = Shows { mine: true, viewer: true, duration_s: 100.0, can_smaller: true, can_larger: true, ..Default::default() };
        assert_eq!(control(at(uv(512.0, 35.0)).unwrap(), &viewer), None, "the timeline is the owner's");
        assert_eq!(control(at(uv(64.0, 112.0)).unwrap(), &viewer), None);
        assert_eq!(control(at(uv(750.0, 112.0)).unwrap(), &viewer), None);
        assert_eq!(control(at(uv(824.0, 112.0)).unwrap(), &viewer), None);
        assert_eq!(control(at(uv(676.0, 112.0)).unwrap(), &viewer), None, "YouTube is the owner's");
        assert_eq!(control(at(uv(482.0, 112.0)).unwrap(), &viewer), Some(Control::Mute));
        assert_eq!(control(at(uv(632.0, 112.0)).unwrap(), &viewer), Some(Control::Volume(1.0)));
        assert_eq!(control(at(uv(972.0, 112.0)).unwrap(), &viewer), Some(Control::Close));
    }

    #[test]
    fn with_the_world_s_video_only_the_way_back_the_size_and_close_work() {
        let world = Shows { mine: false, duration_s: 100.0, can_smaller: true, can_larger: false, ..Default::default() };
        assert_eq!(control(at(uv(512.0, 35.0)).unwrap(), &world), None);
        assert_eq!(control(at(uv(64.0, 112.0)).unwrap(), &world), None);
        assert_eq!(control(at(uv(482.0, 112.0)).unwrap(), &world), None);
        assert_eq!(control(at(uv(676.0, 112.0)).unwrap(), &world), Some(Control::YouTube), "a video to play instead");
        assert_eq!(control(at(uv(750.0, 112.0)).unwrap(), &world), Some(Control::Mode));
        assert_eq!(control(at(uv(898.0, 112.0)).unwrap(), &world), None, "already the largest");
        assert_eq!(control(at(uv(972.0, 112.0)).unwrap(), &world), Some(Control::Close));
    }
}
