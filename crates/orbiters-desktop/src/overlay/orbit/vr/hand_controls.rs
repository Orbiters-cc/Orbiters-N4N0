//! The hand player's controls in a headset (batch 1214): a bar over the bottom of the screen while a laser is on it. The
//! timeline across its top; under it play or pause, stop and the time on the left; the world's video or ours, smaller,
//! larger, the sound and close on the right. Each round button says its name over it while pointed.

use super::super::panels::look::{self, Tiles as _};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Stroke};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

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
    pub volume: f32,
    pub muted: bool,
    pub can_smaller: bool,
    pub can_larger: bool,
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
}

const TIMELINE: Rect = Rect { min: egui::Pos2 { x: 28.0, y: 18.0 }, max: egui::Pos2 { x: 996.0, y: 52.0 } };
const ROW_Y: f32 = 112.0;
const ROUND: f32 = 64.0;
const SLIDER: Rect = Rect { min: egui::Pos2 { x: 548.0, y: 96.0 }, max: egui::Pos2 { x: 668.0, y: 128.0 } };

fn round_at(x: f32) -> Rect {
    Rect::from_center_size(pos2(x, ROW_Y), vec2(ROUND, ROUND))
}

/// The round buttons and where their centres are.
fn rounds() -> [(ControlAt, f32); 7] {
    [
        (ControlAt::PlayPause, 64.0),
        (ControlAt::Stop, 140.0),
        (ControlAt::Mute, 506.0),
        (ControlAt::Mode, 728.0),
        (ControlAt::Smaller, 804.0),
        (ControlAt::Larger, 880.0),
        (ControlAt::Close, 956.0),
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
    let can_seek = shows.mine && !shows.live && shows.duration_s > 0.0;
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
    let font = look::font(22.0, weight::SEMIBOLD);
    let time = if !shows.mine {
        tr("The world's video").to_string()
    } else if shows.live {
        tr("Live").to_string()
    } else {
        format!("{} / {}", clock(shows.position_s), clock(shows.duration_s))
    };
    p.text(pos2(186.0, ROW_Y), Align2::LEFT_CENTER, time, font, look::label());
    // The sound's slider.
    let on = shows.mine && !shows.muted;
    p.rect_filled(Rect::from_center_size(SLIDER.center(), vec2(SLIDER.width(), 6.0)), 3.0, Color32::from_white_alpha(40));
    if on {
        let x = SLIDER.left() + SLIDER.width() * shows.volume.clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_max(pos2(SLIDER.left(), SLIDER.center().y - 3.0), pos2(x, SLIDER.center().y + 3.0)), 3.0, look::label());
        p.circle_filled(pos2(x, SLIDER.center().y), if pointed == Some(ControlAt::Volume) { 11.0 } else { 8.0 }, Color32::WHITE);
    }
    for (c, x) in rounds() {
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
            ControlAt::Close => (icons::X, tr("Close"), true),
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
        assert_eq!(control(at(uv(506.0, 112.0)).unwrap(), &mine), Some(Control::Mute));
        assert_eq!(control(at(uv(608.0, 112.0)).unwrap(), &mine), Some(Control::Volume(0.5)));
        assert_eq!(control(at(uv(728.0, 112.0)).unwrap(), &mine), Some(Control::Mode));
        assert_eq!(control(at(uv(804.0, 112.0)).unwrap(), &mine), Some(Control::Smaller));
        assert_eq!(control(at(uv(880.0, 112.0)).unwrap(), &mine), Some(Control::Larger));
        assert_eq!(control(at(uv(956.0, 112.0)).unwrap(), &mine), Some(Control::Close));
        assert_eq!(at(uv(330.0, 150.0)), None, "the time is no control");
    }

    #[test]
    fn with_the_world_s_video_only_the_way_back_the_size_and_close_work() {
        let world = Shows { mine: false, duration_s: 100.0, can_smaller: true, can_larger: false, ..Default::default() };
        assert_eq!(control(at(uv(512.0, 35.0)).unwrap(), &world), None);
        assert_eq!(control(at(uv(64.0, 112.0)).unwrap(), &world), None);
        assert_eq!(control(at(uv(506.0, 112.0)).unwrap(), &world), None);
        assert_eq!(control(at(uv(728.0, 112.0)).unwrap(), &world), Some(Control::Mode));
        assert_eq!(control(at(uv(880.0, 112.0)).unwrap(), &world), None, "already the largest");
        assert_eq!(control(at(uv(956.0, 112.0)).unwrap(), &world), Some(Control::Close));
    }
}
