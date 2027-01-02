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
    /// The avatar's screen is looked for again and the video put on it.
    Reposition,
    /// The next of the designs the avatar carries of the player.
    Design,
    /// The quality picker's sizes up, or put away.
    Quality,
    /// The size at this place in [`Shows::choices`] (for this person alone).
    Choose(u8),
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
    /// The avatar carries several designs of the player: a button for the next.
    pub designs: bool,
    /// Someone else's video followed: only the sound and stopping work.
    pub viewer: bool,
    /// On the world's video, the avatar's screen says the world shares no picture with it (batch 1216).
    pub no_world_picture: bool,
    /// The quality picker's button (batch 1230): the size playing ("Auto · 720p"); empty: no picker (no sizes known).
    pub quality: String,
    /// Its sizes, by name ("Auto", "1080p"…), and the one chosen.
    pub choices: Vec<String>,
    pub chosen: Option<u8>,
    /// The sizes are up in place of the buttons.
    pub quality_open: bool,
    /// The control a laser is on.
    pub pointed: Option<ControlAt>,
    pub pressed: bool,
}

/// The quality picker's part of what the bar shows, from `session` (none on the world's video).
pub fn with_quality(mut shows: Shows, session: Option<&crate::hand_player::Session>, open: bool) -> Shows {
    use crate::hand_player::quality;
    let Some(session) = session else { return shows };
    let offered = session.qualities();
    if offered.is_empty() {
        return shows;
    }
    let choices = quality::choices(&offered);
    shows.quality = quality::label(session.quality(), session.playing_lines());
    shows.chosen = choices.iter().position(|q| *q == session.quality()).map(|i| i as u8);
    shows.choices = choices.iter().map(|q| q.name()).collect();
    shows.quality_open = open;
    shows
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
    Reposition,
    Design,
    Quality,
    Choice(u8),
}

const TIMELINE: Rect = Rect { min: egui::Pos2 { x: 28.0, y: 18.0 }, max: egui::Pos2 { x: 996.0, y: 52.0 } };
const ROW_Y: f32 = 112.0;
const ROUND: f32 = 64.0;

/// Whether the row holds one button more, and all of it stands closer.
fn close_together(shows: &Shows) -> bool {
    shows.designs && !shows.viewer
}

/// Where the sound's button is; the time runs up to it.
fn mute_x(shows: &Shows) -> f32 {
    if close_together(shows) { 384.0 } else { 412.0 }
}

fn slider(shows: &Shows) -> Rect {
    let left = mute_x(shows) + 44.0;
    Rect::from_min_max(pos2(left, 96.0), pos2(left + if close_together(shows) { 92.0 } else { 100.0 }, 128.0))
}

/// The quality picker's button, at the end of the timeline's row (the timeline stops short of it).
const QUALITY: Rect = Rect { min: egui::Pos2 { x: 850.0, y: 15.0 }, max: egui::Pos2 { x: 996.0, y: 55.0 } };

fn timeline(shows: &Shows) -> Rect {
    if shows.quality.is_empty() { TIMELINE } else { Rect::from_min_max(TIMELINE.min, pos2(QUALITY.left() - 22.0, TIMELINE.max.y)) }
}

/// The sizes' places, in a row centred where the buttons are.
fn choice_rects(n: usize) -> Vec<Rect> {
    let (w, gap) = (112.0, 10.0);
    let total = n as f32 * w + n.saturating_sub(1) as f32 * gap;
    let left = PX[0] as f32 / 2.0 - total / 2.0;
    (0..n).map(|i| Rect::from_center_size(pos2(left + w / 2.0 + i as f32 * (w + gap), ROW_Y), vec2(w, 56.0))).collect()
}

fn round_at(x: f32, shows: &Shows) -> Rect {
    let size = if close_together(shows) { 58.0 } else { ROUND };
    Rect::from_center_size(pos2(x, ROW_Y), vec2(size, size))
}

/// The round buttons and where their centres are.
fn rounds(shows: &Shows) -> Vec<(ControlAt, f32)> {
    let right = [ControlAt::Reposition, ControlAt::YouTube, ControlAt::Design, ControlAt::Mode, ControlAt::Smaller, ControlAt::Larger, ControlAt::Close];
    let (step, designs) = if close_together(shows) { (67.0, true) } else { (74.0, false) };
    let right: Vec<ControlAt> = right.into_iter().filter(|c| designs || *c != ControlAt::Design).collect();
    let last = right.len() - 1;
    let mut all = vec![(ControlAt::PlayPause, 64.0), (ControlAt::Stop, 140.0), (ControlAt::Mute, mute_x(shows))];
    all.extend(right.into_iter().enumerate().map(|(i, c)| (c, 972.0 - (last - i) as f32 * step)));
    all
}

/// What is at `uv` (0 to 1 over the bar, as it shows `shows`), and the share along it for the timeline and the slider.
pub fn at(uv: [f32; 2], shows: &Shows) -> Option<(ControlAt, f32)> {
    let p = pos2(uv[0] * PX[0] as f32, uv[1] * PX[1] as f32);
    if !shows.quality.is_empty() && QUALITY.expand(6.0).contains(p) {
        return Some((ControlAt::Quality, 0.0));
    }
    let line = timeline(shows);
    if line.expand2(vec2(0.0, 14.0)).contains(p) {
        return Some((ControlAt::Timeline, ((p.x - line.left()) / line.width()).clamp(0.0, 1.0)));
    }
    if shows.quality_open {
        return choice_rects(shows.choices.len()).iter().position(|r| r.expand(4.0).contains(p)).map(|i| (ControlAt::Choice(i as u8), 0.0));
    }
    let sound = slider(shows);
    if sound.expand2(vec2(8.0, 16.0)).contains(p) {
        return Some((ControlAt::Volume, ((p.x - sound.left()) / sound.width()).clamp(0.0, 1.0)));
    }
    let near = if close_together(shows) { 4.5 } else { 5.0 };
    rounds(shows).into_iter().find(|(_, x)| round_at(*x, shows).expand2(vec2(near, 6.0)).contains(p)).map(|(c, _)| (c, 0.0))
}

/// The press `at` gives, as the bar shows `shows` (a disabled one gives nothing).
pub fn control(at: (ControlAt, f32), shows: &Shows) -> Option<Control> {
    match at.0 {
        ControlAt::Quality if !shows.quality.is_empty() => return Some(Control::Quality),
        ControlAt::Choice(i) if shows.quality_open && usize::from(i) < shows.choices.len() => return Some(Control::Choose(i)),
        ControlAt::Quality | ControlAt::Choice(_) => return None,
        _ => {}
    }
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
        ControlAt::Reposition if shows.mine => Control::Reposition,
        ControlAt::Design if shows.designs => Control::Design,
        ControlAt::Reposition | ControlAt::Design | ControlAt::Quality | ControlAt::Choice(_) => return None,
    })
}

/// The slider a trigger was closed on, while it stays closed: the bar gives it wherever the laser goes, on it or past its ends.
pub fn dragged(from: ControlAt, uv_x: f32, shows: &Shows) -> Option<Control> {
    let along = match from {
        ControlAt::Volume => slider(shows),
        ControlAt::Timeline => timeline(shows),
        _ => return None,
    };
    control((from, ((uv_x * PX[0] as f32 - along.left()) / along.width()).clamp(0.0, 1.0)), shows)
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
    let line = timeline(shows);
    let bar = Rect::from_center_size(line.center(), vec2(line.width(), if pointed == Some(ControlAt::Timeline) { 12.0 } else { 8.0 }));
    p.rect_filled(bar, 6.0, Color32::from_white_alpha(40));
    if shows.mine && shows.duration_s > 0.0 && !shows.live {
        let share = (shows.position_s / shows.duration_s).clamp(0.0, 1.0) as f32;
        let done = Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * share, bar.max.y));
        p.rect_filled(done, 6.0, look::accent());
        if can_seek {
            p.circle_filled(pos2(done.right(), bar.center().y), if pointed == Some(ControlAt::Timeline) { 11.0 } else { 8.0 }, Color32::WHITE);
        }
    }
    if !shows.quality.is_empty() {
        quality_button(p, shows);
    }
    if shows.quality_open {
        // The sizes in place of the buttons: for this person alone.
        for (i, (rect, name)) in choice_rects(shows.choices.len()).into_iter().zip(&shows.choices).enumerate() {
            let chosen = shows.chosen == Some(i as u8);
            let hovered = pointed == Some(ControlAt::Choice(i as u8));
            let fill = if hovered && shows.pressed { look::tile_down() } else if hovered { theme::alpha(look::accent(), 0.3) } else { look::tile() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            if chosen {
                p.rect_stroke(rect.shrink(1.0), look::radius(rect.height() / 2.0 - 1.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
            }
            let (name, font) = super::super::panels::fitted(p, name, 21.0, if chosen { weight::BOLD } else { weight::SEMIBOLD }, rect.width() - 16.0, 14.0);
            p.text(rect.center(), Align2::CENTER_CENTER, name, font, if chosen { look::accent() } else { look::label() });
        }
        return;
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
    let (time, font) = super::super::panels::fitted(p, &time, 22.0, weight::SEMIBOLD, mute_x(shows) - ROUND / 2.0 - 12.0 - left, 15.0);
    let ink = if shows.no_world_picture && !shows.mine { theme::WARN } else { look::label() };
    p.text(pos2(left, ROW_Y), Align2::LEFT_CENTER, time, font, ink);
    // The sound's slider.
    let on = shows.mine && !shows.muted;
    let sound = slider(shows);
    p.rect_filled(Rect::from_center_size(sound.center(), vec2(sound.width(), 6.0)), 3.0, Color32::from_white_alpha(40));
    if on {
        let x = sound.left() + sound.width() * shows.volume.clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_max(pos2(sound.left(), sound.center().y - 3.0), pos2(x, sound.center().y + 3.0)), 3.0, look::label());
        p.circle_filled(pos2(x, sound.center().y), if pointed == Some(ControlAt::Volume) { 11.0 } else { 8.0 }, Color32::WHITE);
    }
    for (c, x) in rounds(shows) {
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
            ControlAt::Reposition => (icons::CROSSHAIR_SIMPLE, tr("Reposition"), shows.mine),
            ControlAt::Design => (icons::PALETTE, tr("Change design"), true),
            ControlAt::Timeline | ControlAt::Volume | ControlAt::Quality | ControlAt::Choice(_) => continue,
        };
        let hovered = pointed == Some(c);
        round(p, round_at(x, shows), glyph, can, hovered, hovered && shows.pressed, name, c == ControlAt::PlayPause);
    }
}

/// The quality picker's button: the size playing on a pill, a caret that turns over while the sizes are up.
fn quality_button(p: &Painter, shows: &Shows) {
    let hovered = shows.pointed == Some(ControlAt::Quality);
    let fill = if hovered && shows.pressed { look::tile_down() } else if hovered || shows.quality_open { theme::alpha(look::accent(), 0.3) } else { look::tile() };
    p.tile_filled(QUALITY, look::radius(QUALITY.height() / 2.0), fill);
    let (label, font) = super::super::panels::fitted(p, &shows.quality, 19.0, weight::SEMIBOLD, QUALITY.width() - 54.0, 13.0);
    p.text(pos2(QUALITY.left() + 16.0, QUALITY.center().y), Align2::LEFT_CENTER, label, font, look::label());
    let c = pos2(QUALITY.right() - 20.0, QUALITY.center().y);
    let dy = if shows.quality_open { -3.5 } else { 3.5 };
    p.line(vec![pos2(c.x - 6.0, c.y - dy), pos2(c.x, c.y + dy), pos2(c.x + 6.0, c.y - dy)], Stroke::new(2.4, look::label()));
    if hovered {
        // What it is and whose it is, on a tag beside the pill over the timeline's end (above is the bar's edge, under it
        // the round buttons).
        let name = tr("Video quality: changes only what you see");
        let galley = p.layout_no_wrap(name.to_string(), look::font(19.0, weight::SEMIBOLD), look::label());
        let wide = galley.size().x + 28.0;
        let tag = Rect::from_min_size(pos2((QUALITY.left() - 8.0 - wide).max(8.0), QUALITY.center().y - 17.0), vec2(wide, 34.0));
        p.tile_filled(tag, look::radius(9.0), Color32::from_black_alpha(240));
        let at = tag.center() - galley.size() / 2.0;
        p.galley(at, galley, look::label());
    }
}

/// The video's still picture over the whole screen (16:9, as [`MESSAGE_PX`]), darkened a little under what is happening:
/// shown from the press until the first moving picture (batch 1230, F9).
pub fn paint_still(p: &Painter, picture: egui::TextureId) {
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(MESSAGE_PX[0] as f32, MESSAGE_PX[1] as f32));
    p.rect_filled(whole, 0.0, Color32::BLACK);
    p.image(picture, whole, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    // A dark band at the bottom for the words, the rest left as it is.
    let band = Rect::from_min_max(pos2(0.0, whole.bottom() - 132.0), whole.max);
    p.rect_filled(band, 0.0, Color32::from_black_alpha(150));
    let words = tr("Opening the video…");
    let (words, font) = super::super::panels::fitted(p, words, 30.0, weight::SEMIBOLD, whole.width() - 200.0, 20.0);
    let text_w = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x;
    let left = whole.center().x - (40.0 + 14.0 + text_w) / 2.0;
    widgets::icon(p, pos2(left + 20.0, band.center().y), icons::MONITOR_PLAY, 40.0, look::label());
    p.text(pos2(left + 54.0, band.center().y), Align2::LEFT_CENTER, words, font, look::label());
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
    /// Each hand's trigger, or its finger on the bar, was closed at the last turn.
    closed_was: [bool; 2],
    touch: [Touch; 2],
    drag: Drag,
}

/// A finger touches the bar this near its face, and has let it go past the second.
const TOUCH_M: [f32; 2] = [0.012, 0.028];
/// Nearer than this, what is under it shows as pointed.
pub(super) const NEAR_M: f32 = 0.06;

/// A finger at the bar: it has to come from off it, so that a hand holding the screen by its edge presses nothing.
#[derive(Clone, Copy, Default)]
pub(super) struct Touch {
    came: bool,
    on: bool,
}

impl Touch {
    pub(super) fn turn(&mut self, away: f32) -> bool {
        if away > TOUCH_M[1] {
            *self = Self { came: true, on: false };
        } else if away <= TOUCH_M[0] && self.came {
            self.on = true;
        }
        self.on
    }
}

/// The slider each hand holds, from where it was pressed until it is let go.
#[derive(Clone, Copy, Default)]
struct Drag {
    held: [Option<ControlAt>; 2],
    to: Option<Control>,
    /// The timeline is taken elsewhere than where it was pressed: the video goes there when it is let go.
    later: bool,
}

impl Drag {
    /// A turn of hand `h`: `pressed` just now at `on`, or `closed` still with the laser `along` the bar. What the video is to do.
    fn turn(&mut self, h: usize, pressed: bool, closed: bool, on: Option<(ControlAt, f32)>, along: Option<f32>, shows: &Shows) -> Option<Control> {
        if pressed {
            let done = on.and_then(|at| control(at, shows));
            self.held[h] = on.map(|at| at.0).filter(|c| done.is_some() && matches!(c, ControlAt::Volume | ControlAt::Timeline));
            if self.held[h].is_some() {
                self.to = done;
                self.later = false;
            }
            return done;
        }
        if !closed {
            return (self.held[h].take() == Some(ControlAt::Timeline) && std::mem::take(&mut self.later)).then_some(self.to).flatten();
        }
        let (from, x) = self.held[h].zip(along)?;
        let to = dragged(from, x, shows).filter(|to| self.to != Some(*to))?;
        self.to = Some(to);
        if from == ControlAt::Timeline {
            self.later = true;
            return None;
        }
        Some(to)
    }

    /// Where the timeline is being taken (a share of the video).
    fn seeking(&self) -> Option<f32> {
        match self.to {
            Some(Control::Seek(share)) if self.later => Some(share),
            _ => None,
        }
    }
}

impl Bar {
    /// `slot`: its overlay's name among this process's (after the key).
    pub(super) fn new(slot: &'static str, sort_order: u32) -> Self {
        Self { slot, sort_order, bar: None, until: None, painted: None, visible: false, closed_was: [false; 2], touch: Default::default(), drag: Drag::default() }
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
    /// Whether the bar is up (a laser on the screen, or just left it).
    pub(super) fn up(&self) -> bool {
        self.visible
    }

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
        let mut along: [Option<f32>; 2] = [None; 2];
        let mut touching = [false; 2];
        let mut ends: [Option<(space::V3, Matrix34)>; 2] = [None; 2];
        for hand in 0..2 {
            let Some(tip) = lasers[hand] else { continue };
            let (origin, direction) = space::ray(&tip);
            let shown = self.until.is_some_and(|t| t > now);
            let in_view = |hit: &space::Hit| poses[0].pose_is_valid && crate::overlay::actions::hit_in_view(cx.steamvr, &poses[0].device_to_absolute, hit.point);
            // A finger at it, before the laser that comes out of the same hand.
            let finger = space::position(&tip);
            let (under, away) = bar.nearest(finger);
            touching[hand] = self.touch[hand].turn(away) && shown;
            if screen.nearest(finger).1 <= NEAR_M {
                self.until = Some(now + LINGER);
            }
            if self.drag.held[hand].is_some() {
                // A slider held goes on wherever the laser or the finger goes, past its ends and off the bar too.
                if let Some(hit) = if touching[hand] { Some(under) } else { bar.plane_hit(origin, direction) } {
                    along[hand] = Some(hit.uv[0]);
                    ends[hand] = Some((hit.point, bar_pose));
                }
                on_bar[hand] = self.drag.held[hand].map(|c| (c, 0.0));
                self.until = Some(now + LINGER);
            } else if shown && away <= NEAR_M && in_view(&under) {
                on_bar[hand] = at(under.uv, &shows);
                self.until = Some(now + LINGER);
            } else if let Some(hit) = bar.hit(origin, direction, 0.0).filter(|hit| shown && in_view(hit)) {
                on_bar[hand] = at(hit.uv, &shows);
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
        let closed: [bool; 2] = std::array::from_fn(|h| triggers[h] || touching[h]);
        shows.pressed = (0..2).any(|h| on_bar[h].is_some() && closed[h]);
        let mut pressed = None;
        for h in 0..2 {
            let edge = self.visible && closed[h] && !self.closed_was[h] && (touching[h] || cx.actions.blocked_active()[h]);
            pressed = pressed.or(self.drag.turn(h, edge, closed[h], on_bar[h], along[h], &shows));
        }
        self.closed_was = closed;
        if let Some(share) = self.drag.seeking() {
            shows.position_s = f64::from(share) * shows.duration_s;
        }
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
            Some(Laser { device, finger: None, grip: poses[device as usize].device_to_absolute, tip: lasers[h]?, eyes: space::position(&head), end, surface, pressed: triggers[h] })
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
        assert_eq!(control(at(uv(512.0, 35.0), &mine).unwrap(), &mine), Some(Control::Seek((512.0 - 28.0) / 968.0)));
        assert_eq!(control(at(uv(64.0, 112.0), &mine).unwrap(), &mine), Some(Control::PlayPause));
        assert_eq!(control(at(uv(140.0, 112.0), &mine).unwrap(), &mine), Some(Control::Stop));
        assert_eq!(control(at(uv(412.0, 112.0), &mine).unwrap(), &mine), Some(Control::Mute));
        assert_eq!(control(at(uv(506.0, 112.0), &mine).unwrap(), &mine), Some(Control::Volume(0.5)));
        assert_eq!(control(at(uv(602.0, 112.0), &mine).unwrap(), &mine), Some(Control::Reposition));
        assert_eq!(control(at(uv(676.0, 112.0), &mine).unwrap(), &mine), Some(Control::YouTube));
        assert_eq!(control(at(uv(750.0, 112.0), &mine).unwrap(), &mine), Some(Control::Mode));
        assert_eq!(control(at(uv(824.0, 112.0), &mine).unwrap(), &mine), Some(Control::Smaller));
        assert_eq!(control(at(uv(898.0, 112.0), &mine).unwrap(), &mine), Some(Control::Larger));
        assert_eq!(control(at(uv(972.0, 112.0), &mine).unwrap(), &mine), Some(Control::Close));
        assert_eq!(at(uv(330.0, 150.0), &mine), None, "the time is no control");
    }

    /// Change design is on the bar of an avatar with several, whatever it shows, and nowhere else; all the others keep their places apart.
    #[test]
    fn change_design_is_there_when_the_avatar_has_others() {
        let one = Shows { mine: true, duration_s: 100.0, can_smaller: true, can_larger: true, ..Default::default() };
        assert!(rounds(&one).iter().all(|(c, _)| *c != ControlAt::Design));
        let viewer = Shows { designs: true, viewer: true, ..one.clone() };
        assert!(rounds(&viewer).iter().all(|(c, _)| *c != ControlAt::Design), "someone else's player");
        for mine in [true, false] {
            let shows = Shows { designs: true, mine, ..one.clone() };
            for (c, x) in rounds(&shows) {
                assert_eq!(at(uv(x, ROW_Y), &shows).map(|a| a.0), Some(c), "{c:?}");
            }
            let x = rounds(&shows).into_iter().find(|(c, _)| *c == ControlAt::Design).unwrap().1;
            assert_eq!(control(at(uv(x, ROW_Y), &shows).unwrap(), &shows), Some(Control::Design));
            let places: Vec<Rect> = rounds(&shows).into_iter().map(|(_, x)| round_at(x, &shows)).chain([slider(&shows)]).collect();
            assert!(places.iter().enumerate().all(|(i, a)| places[..i].iter().all(|b| !a.intersects(*b))));
            assert_eq!(dragged(ControlAt::Volume, slider(&shows).right() / PX[0] as f32, &shows), mine.then_some(Control::Volume(1.0)));
        }
    }

    /// A slider held follows the laser past its ends and off the bar; what is no slider is not dragged, nor what is not this person's.
    #[test]
    fn the_sound_and_the_timeline_are_dragged() {
        let mine = Shows { mine: true, duration_s: 100.0, ..Default::default() };
        let x = |px: f32| px / PX[0] as f32;
        assert_eq!(dragged(ControlAt::Volume, x(481.0), &mine), Some(Control::Volume(0.25)));
        assert_eq!(dragged(ControlAt::Volume, x(900.0), &mine), Some(Control::Volume(1.0)));
        assert_eq!(dragged(ControlAt::Volume, -0.4, &mine), Some(Control::Volume(0.0)));
        assert_eq!(dragged(ControlAt::Timeline, x(512.0), &mine), Some(Control::Seek((512.0 - 28.0) / 968.0)));
        assert_eq!(dragged(ControlAt::PlayPause, x(512.0), &mine), None);
        assert_eq!(dragged(ControlAt::Timeline, x(512.0), &Shows { viewer: true, ..mine.clone() }), None);
        assert_eq!(dragged(ControlAt::Volume, x(481.0), &Shows { mine: false, ..mine.clone() }), None);
        // The sound follows the hand turn by turn, and stays where it is let go.
        let mut drag = Drag::default();
        assert_eq!(drag.turn(1, true, true, at(uv(506.0, 112.0), &mine), None, &mine), Some(Control::Volume(0.5)));
        assert_eq!(drag.turn(1, false, true, None, Some(x(531.0)), &mine), Some(Control::Volume(0.75)));
        assert_eq!(drag.turn(1, false, true, None, Some(x(531.0)), &mine), None, "nothing new");
        assert_eq!(drag.turn(0, false, false, None, None, &mine), None, "the other hand is not holding it");
        assert_eq!(drag.turn(1, false, true, None, Some(x(700.0)), &mine), Some(Control::Volume(1.0)));
        assert_eq!(drag.turn(1, false, false, None, None, &mine), None);
        assert_eq!(drag.turn(1, false, true, None, Some(x(481.0)), &mine), None, "let go");
        // The video goes where the timeline was let go, once.
        assert!(matches!(drag.turn(0, true, true, at(uv(270.0, 35.0), &mine), None, &mine), Some(Control::Seek(_))));
        assert_eq!(drag.seeking(), None);
        assert_eq!(drag.turn(0, false, true, None, Some(x(512.0)), &mine), None);
        assert_eq!(drag.seeking(), Some(0.5));
        assert_eq!(drag.turn(1, false, false, None, None, &mine), None);
        assert_eq!(drag.turn(0, false, false, None, None, &mine), Some(Control::Seek(0.5)));
        assert_eq!(drag.seeking(), None);
        // A press on a button holds nothing.
        assert_eq!(drag.turn(0, true, true, at(uv(64.0, 112.0), &mine), None, &mine), Some(Control::PlayPause));
        assert_eq!(drag.turn(0, false, true, None, Some(x(506.0)), &mine), None);
    }

    #[test]
    fn a_finger_presses_by_coming_to_the_bar() {
        let mut t = Touch::default();
        assert!(!t.turn(0.005), "it was there already, holding the screen");
        assert!(!t.turn(0.02));
        assert!(!t.turn(0.05));
        assert!(!t.turn(0.02));
        assert!(t.turn(0.01) && t.turn(0.02), "held through a tremble");
        assert!(!t.turn(0.03));
        assert!(t.turn(0.0));
    }

    #[test]
    fn on_a_screen_followed_only_the_sound_and_stopping_work() {
        let viewer = Shows { mine: true, viewer: true, duration_s: 100.0, can_smaller: true, can_larger: true, ..Default::default() };
        assert_eq!(control(at(uv(512.0, 35.0), &viewer).unwrap(), &viewer), None, "the timeline is the owner's");
        assert_eq!(control(at(uv(64.0, 112.0), &viewer).unwrap(), &viewer), None);
        assert_eq!(control(at(uv(750.0, 112.0), &viewer).unwrap(), &viewer), None);
        assert_eq!(control(at(uv(824.0, 112.0), &viewer).unwrap(), &viewer), None);
        assert_eq!(control(at(uv(676.0, 112.0), &viewer).unwrap(), &viewer), None, "YouTube is the owner's");
        assert_eq!(control(at(uv(412.0, 112.0), &viewer).unwrap(), &viewer), Some(Control::Mute));
        assert_eq!(control(at(uv(560.0, 112.0), &viewer).unwrap(), &viewer), Some(Control::Volume(1.0)));
        assert_eq!(control(at(uv(602.0, 112.0), &viewer).unwrap(), &viewer), None);
        assert_eq!(control(at(uv(972.0, 112.0), &viewer).unwrap(), &viewer), Some(Control::Close));
    }

    #[test]
    fn with_the_world_s_video_only_the_way_back_the_size_and_close_work() {
        let world = Shows { mine: false, duration_s: 100.0, can_smaller: true, can_larger: false, ..Default::default() };
        assert_eq!(control(at(uv(512.0, 35.0), &world).unwrap(), &world), None);
        assert_eq!(control(at(uv(64.0, 112.0), &world).unwrap(), &world), None);
        assert_eq!(control(at(uv(412.0, 112.0), &world).unwrap(), &world), None);
        assert_eq!(control(at(uv(602.0, 112.0), &world).unwrap(), &world), None);
        assert_eq!(control(at(uv(676.0, 112.0), &world).unwrap(), &world), Some(Control::YouTube), "a video to play instead");
        assert_eq!(control(at(uv(750.0, 112.0), &world).unwrap(), &world), Some(Control::Mode));
        assert_eq!(control(at(uv(898.0, 112.0), &world).unwrap(), &world), None, "already the largest");
        assert_eq!(control(at(uv(972.0, 112.0), &world).unwrap(), &world), Some(Control::Close));
    }

    #[test]
    fn the_quality_picker_opens_its_sizes_in_place_of_the_buttons_for_the_owner_and_a_viewer() {
        for viewer in [false, true] {
            let mut shows = Shows { mine: true, viewer, duration_s: 100.0, quality: "Auto · 720p".into(), choices: ["Auto", "1080p", "720p", "360p"].map(String::from).to_vec(), chosen: Some(0), ..Default::default() };
            // The pill at the end of the timeline's row; the timeline stops short of it.
            assert_eq!(control(at(uv(930.0, 35.0), &shows).unwrap(), &shows), Some(Control::Quality));
            assert_eq!(at(uv(800.0, 35.0), &shows).map(|a| a.0), Some(ControlAt::Timeline));
            // Without sizes known, no picker: the timeline runs to the end as before.
            let none = Shows { quality: String::new(), choices: Vec::new(), ..shows.clone() };
            assert_eq!(at(uv(930.0, 35.0), &none).map(|a| a.0), Some(ControlAt::Timeline));
            // Up: the sizes take the buttons' row, each its own press; the time and the buttons are not pressed.
            shows.quality_open = true;
            let rects = choice_rects(4);
            for (i, r) in rects.iter().enumerate() {
                assert_eq!(control(at(uv(r.center().x, r.center().y), &shows).unwrap(), &shows), Some(Control::Choose(i as u8)));
            }
            assert!(rects.iter().all(|r| r.left() >= 0.0 && r.right() <= PX[0] as f32));
            assert_eq!(at(uv(972.0, 112.0), &shows), None);
        }
        // Eight sizes (Auto and seven) still fit the bar.
        assert!(choice_rects(8).iter().all(|r| r.left() >= 0.0 && r.right() <= PX[0] as f32));
    }
}
