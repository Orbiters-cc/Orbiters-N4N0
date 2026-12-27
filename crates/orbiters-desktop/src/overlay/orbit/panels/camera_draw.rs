//! Camera-panel tile drawing, status wording, and 3D photo capture button rendering.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::overlay::orbit::zones::{self, Ring, Zone};
#[allow(unused_imports)]
use super::look::Tiles as _;
#[allow(unused_imports)]
use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
#[allow(unused_imports)]
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2};
#[allow(unused_imports)]
use orbiters_core::settings::{MenuLook, OrbitLayout, OrbitSettings, VrMotion};
#[allow(unused_imports)]
use orbiters_i18n::{mark, tr, tr_ctx, tr_latin};
#[allow(unused_imports)]
use orbiters_n4n0_core::menu::{PhotoMode, Target};
#[allow(unused_imports)]
use orbiters_ui::theme::{self, weight};
#[allow(unused_imports)]
use orbiters_ui::{icons, widgets};
#[allow(unused_imports)]
use std::path::PathBuf;

/// The overlay's pill track behind a segmented selector (shared by Pictures' filter and Social's period selector).
pub(in crate::overlay::orbit) fn draw_segmented_track(p: &Painter, track: Rect) {
    p.tile_filled(track, look::radius(track.height() / 2.0), look::tile());
}

/// One segment inside [`draw_segmented_track`]: white pill with dark ink when selected, hover tile under the pointer,
/// plain track otherwise.
pub(in crate::overlay::orbit) fn draw_segmented_option(p: &Painter, rect: Rect, label: &str, font: FontId, on: bool, hovered: bool) {
    if on {
        p.tile_filled(rect, look::radius(rect.height() / 2.0), Color32::WHITE);
    } else if hovered {
        p.tile_filled(rect, look::radius(rect.height() / 2.0), look::tile_hover());
    }
    let ink = if on {
        theme::ink_900()
    } else if hovered {
        look::label()
    } else {
        look::muted()
    };
    p.text(rect.center(), Align2::CENTER_CENTER, fit(p, label, &font, (rect.width() - 8.0).max(8.0)), font, ink);
}

/// A tile beside VRChat's camera: solid, as the wing's are in a headset; lit in its colour while what it started runs; greyed when it cannot work.
pub(super) fn camera_tile_back(p: &Painter, rect: Rect, hovered: bool, pressed: bool, lit: Option<Color32>, off: bool) {
    let round = look::radius(look::TILE_RADIUS);
    match lit {
        Some(tint) => {
            p.tile_filled(rect, round, theme::mix(look::tile(), tint, if pressed { 0.62 } else if hovered { 0.55 } else { 0.42 }));
            p.tile_stroke(rect.shrink(0.75), round, Stroke::new(2.0, tint), egui::StrokeKind::Middle);
        }
        None if off => {
            p.tile_filled(rect, round, theme::alpha(look::tile(), 0.82));
        }
        None => {
            tile_back(p, rect, hovered, pressed, false);
            if hovered && !look::retro() {
                p.tile_stroke(rect.shrink(0.75), round, Stroke::new(2.0, look::accent()), egui::StrokeKind::Middle);
            }
        }
    }
}

/// A camera tile's icon (or a big number in its place) over its name.
pub(super) fn camera_tile_face(p: &Painter, rect: Rect, icon: Option<&str>, number: &str, label: &str, tint: Color32, off: bool) {
    let at = pos2(rect.center().x, rect.center().y - 9.0);
    match icon {
        Some(icon) => widgets::icon(p, at, icon, 24.0, if off { theme::fg_4() } else { tint }),
        None => text(p, at, Align2::CENTER_CENTER, number, 22.0, weight::BOLD, Color32::WHITE),
    }
    camera_label(p, rect, label, if off { theme::fg_4() } else { look::label() });
}

/// A camera tile's name, at its foot, as large as fits: at most 1.3 times VRChat's own labels beside it.
pub(super) fn camera_label(p: &Painter, rect: Rect, label: &str, ink: Color32) {
    let mut size = 10.5;
    while size > 8.5 && p.layout_no_wrap(label.to_string(), look::font(size, weight::SEMIBOLD), ink).size().x > rect.width() - 8.0 {
        size -= 0.5;
    }
    let font = look::font(size, weight::SEMIBOLD);
    p.text(pos2(rect.center().x, rect.bottom() - 13.0), Align2::CENTER_CENTER, fit(p, label, &font, rect.width() - 6.0), font, ink);
}

/// A kit tile's face (batch 1209): its icon over a name of one line, or of two where one does not hold it at a readable size; the icon
/// rises with a second line.
pub(super) fn kit_tile_face(p: &Painter, rect: Rect, icon: &str, label: &str, tint: Color32, ink: Color32) {
    let room = rect.width() - 8.0;
    let one = [10.5, 10.0, 9.5].into_iter().map(|size| look::font(size, weight::SEMIBOLD)).find(|font| p.layout_no_wrap(label.to_string(), font.clone(), ink).size().x <= room);
    match one {
        Some(font) => {
            widgets::icon(p, pos2(rect.center().x, rect.center().y - 9.0), icon, 24.0, tint);
            p.text(pos2(rect.center().x, rect.bottom() - 13.0), Align2::CENTER_CENTER, label, font, ink);
        }
        None => {
            let font = look::font(9.5, weight::SEMIBOLD);
            let mut job = egui::text::LayoutJob::simple(label.to_string(), font, ink, room);
            job.halign = egui::Align::Center;
            job.wrap.max_rows = 2;
            let galley = p.layout_job(job);
            let tall = galley.size().y;
            widgets::icon(p, pos2(rect.center().x, rect.bottom() - 8.0 - tall - 14.0), icon, 22.0, tint);
            p.galley(pos2(rect.center().x, rect.bottom() - 6.0 - tall), galley, ink);
        }
    }
}

/// The lengths the camera's 3D tiles go round, in order.
pub(super) const LENGTHS: [orbiters_core::settings::Photo3dLength; 3] =
    [orbiters_core::settings::Photo3dLength::Quick, orbiters_core::settings::Photo3dLength::Standard, orbiters_core::settings::Photo3dLength::Full];

/// The length after `length`: 1, 4, 8 s, then 1 s again.
pub fn next_length(length: orbiters_core::settings::Photo3dLength) -> orbiters_core::settings::Photo3dLength {
    LENGTHS[(LENGTHS.iter().position(|l| *l == length).unwrap_or(1) + 1) % LENGTHS.len()]
}

/// A length's seconds, as the Capture page names them.
pub fn length_seconds(length: orbiters_core::settings::Photo3dLength) -> u32 {
    match length {
        orbiters_core::settings::Photo3dLength::Quick => 1,
        orbiters_core::settings::Photo3dLength::Standard => 4,
        orbiters_core::settings::Photo3dLength::Full => 8,
    }
}

/// Where a 3D tile's length sits on it (`tile` in the tile's units): its upper right, beside the icon and over the name, as big as
/// leaves the icon and the name their room, for a laser to find from a few steps away.
pub fn length_chip(tile: Rect) -> Rect {
    Rect::from_min_max(pos2(tile.left() + tile.width() * 0.52, tile.top()), pos2(tile.right(), tile.top() + tile.height() * 0.62))
}

/// Where the Video tile has the microphone of the videos (batch 1246), pressed apart from it: its top right corner.
pub fn mic_chip(tile: Rect) -> Rect {
    Rect::from_min_size(pos2(tile.right() - 24.0, tile.top()), vec2(24.0, 24.0))
}

/// That chip: lit while the voice is recorded, or will be.
pub(super) fn draw_mic_chip(p: &Painter, rect: Rect, mic: crate::state::VideoMic, hovered: bool, pressed: bool) {
    use crate::state::VideoMic;
    let ink = match mic {
        VideoMic::On => Color32::WHITE,
        VideoMic::Off => look::muted(),
        VideoMic::Missing => theme::WARN,
    };
    let tint = if mic == VideoMic::On { theme::REC } else { Color32::WHITE };
    let (c, r) = (rect.center(), rect.width().min(rect.height()) / 2.0 - 2.0);
    p.circle_filled(c, r, theme::mix(look::tile(), tint, if pressed { 0.45 } else if hovered { 0.34 } else if mic == VideoMic::On { 0.24 } else { 0.06 }));
    p.circle_stroke(c, r - 0.5, Stroke::new(if hovered { 1.5 } else { 1.0 }, theme::alpha(ink, if hovered { 0.95 } else { 0.5 })));
    widgets::icon(p, c, mic.icon(), r * 1.15, ink);
}

/// The Links tile on a screen (batch 1215), as the QR code's over it: lit while it reads or its links show, the reader's share while it
/// comes the first time, a warning when the camera gave no picture. What it found or missed is said under the tiles ([`camera_words`]).
pub(super) fn draw_links_tile(p: &Painter, rect: Rect, links: &CameraLinks, hovered: bool, pressed: bool) {
    let on = links.busy() || matches!(links, CameraLinks::Found(_));
    let problem = matches!(links, CameraLinks::NoPicture(_) | CameraLinks::Failed(_));
    let tint = if problem { theme::WARN } else { theme::INDIGO };
    camera_tile_back(p, rect, hovered, pressed, on.then_some(tint), false);
    let (icon, label) = match links {
        CameraLinks::Downloading(share) => (icons::CIRCLE_NOTCH, format!("{} %", (share * 100.0).round() as u32)),
        CameraLinks::Reading => (icons::CIRCLE_NOTCH, tr_ctx("the camera's Links tile", "Reading…").to_string()),
        _ if problem => (icons::WARNING, tr_ctx("the camera's tile that reads links", "Links").to_string()),
        _ => (icons::LINK_SIMPLE, tr_ctx("the camera's tile that reads links", "Links").to_string()),
    };
    camera_tile_face(p, rect, Some(icon), "", &label, if on { Color32::WHITE } else { theme::mix(tint, Color32::WHITE, 0.3) }, false);
}

/// What a recording's Stop says beside its square: its clock, or what it is doing.
pub(super) fn stop_words(facts: &Facts) -> String {
    if facts.rec_stopping {
        tr("Stopping…").into()
    } else if facts.rec_starting {
        tr("Starting…").into()
    } else {
        tr!("Stop recording · {time}", time = clock(facts.recording_seconds.unwrap_or(0)))
    }
}

/// A page's site, from its link: what its bar says until the page names itself.
pub(in crate::overlay::orbit) fn web_host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest).to_string()
}

/// Words in a few centred lines.
pub(super) fn wrapped_center(p: &Painter, top: Pos2, words: &str, width: f32) {
    let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(13.5, weight::MEDIUM), look::muted(), width);
    job.wrap.max_rows = 3;
    job.wrap.overflow_character = Some('\u{2026}');
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    p.galley(top, galley, look::muted());
}

/// What the words under the camera's tiles say, most pressing first: what stopped a picture, what is pointed at, where the camera is, what the QR code does, the
/// recording, the capture kit. Nothing when all is well and nothing is pointed at: the tiles say enough.
/// What a press of Reposition came to, said under the camera for a moment (nothing while idle).
pub(super) fn reposition_words(shown: crate::overlay::orbit::camera_reposition::Shown) -> Option<(String, String)> {
    use crate::overlay::orbit::camera_reposition::{Missed, Shown};
    Some(match shown {
        Shown::Idle | Shown::NoMarks => return None,
        Shown::Missed(Missed::NoMarks) => no_marks_words(),
        Shown::Missed(Missed::LocalHidden) => (
            tr("Turn on Local User in VRChat's camera to reposition").into(),
            tr("Your avatar's N4N0 draws the marks Reposition finds, and VRChat's camera leaves your avatar out while Local User is off.").into(),
        ),
        // Measuring and done: the pill alone says it ("Repositioning…", then "Repositioned" fading after about 2 s); the distance is in the
        // log. A line here covered VRChat's Timed and Camera Mode buttons for seconds (batch 1207).
        Shown::Measuring | Shown::Done { .. } => return None,
        Shown::Missed(Missed::Recording) => (
            tr("Reposition after the 3D picture or recording").into(),
            tr("Your avatar's marks never go into a 3D picture or a recording, so Reposition waits for its end.").into(),
        ),
        Shown::Missed(Missed::NotDrawn) => (
            tr("Upload your avatar again to reposition").into(),
            tr("Upload the avatar again from the VRChat SDK panel in Unity (VRChat SDK menu, Show Control Panel).").into(),
        ),
        Shown::Missed(Missed::NoMarksSeen | Missed::NotInView) => (tr("Look at the camera and press again").into(), tr("All of it, and a little around it, needs to be in view.").into()),
        Shown::Missed(Missed::NotFound) => (tr("Look at the camera and press again").into(), tr("Orbiters could not see VRChat's camera well enough. Closer, or in better light, helps.").into()),
        Shown::Missed(Missed::Moving) => (tr("Hold the camera still and press again").into(), tr("It moved too much while Orbiters looked at it.").into()),
    })
}

/// An avatar without N4N0's camera marks: what Reposition needs, in one line, and how.
pub(super) fn no_marks_words() -> (String, String) {
    (tr("Update N4N0 on your avatar to reposition").into(), tr("In Orbiters, My Avatar: update N4N0, then upload the avatar again.").into())
}

pub fn camera_words(facts: &Facts) -> Option<(String, String)> {
    if facts.no_camera() {
        return Some((tr("This engine didn't share VRChat's camera").into(), tr("Video and 3D pictures are unavailable for this game.").into()));
    }
    let camera = &facts.camera;
    // The two tiles beside the 3D pictures are the ways (batch 1209): the line names them.
    let no_kit_words = || (tr("This avatar has no capture kit").to_string(), tr(KIT_WAYS).to_string());
    if let Some(said) = facts.note.clone() {
        return Some(said);
    }
    // Lining up: what to do, whatever is pointed at but its Done.
    if camera.line_up == LineUp::On && !matches!(facts.pointed, Some(Action::CameraLineUp | Action::CameraLineUpReset)) {
        return Some((tr("Line up with VRChat's camera").into(), tr("Point inside the corners, hold the trigger and drag them onto its picture. A corner makes them larger or smaller.").into()));
    }
    if let Some(said) = camera.reposition.and_then(reposition_words) {
        return Some(said);
    }
    if let Some(pointed) = facts.pointed {
        if matches!(pointed, Action::Picture(_)) && facts.no_kit {
            return Some(no_kit_words());
        }
        if let Some(said) = caption(pointed, facts) {
            return Some(said);
        }
    }
    // OSC off where the camera tools need it (batch 1227 D: the owner asked for this warning by name). Nothing of calibration is said here
    // (owner, 2026-12-19): VRChat's own word of its camera corrects the tools silently, and lining up is the round button or Settings'.
    if let Some(off) = camera.osc_off {
        return Some(super::osc_off_words(off));
    }
    if camera.finding {
        return Some((tr("Finding VRChat's camera…").into(), tr("These settle beside it as soon as Orbiters sees it.").into()));
    }
    // A 3D picture asked for from the desktop's column waits until VRChat says where its camera is (L-desk-camera): what to do is said here, by the tile pressed.
    if let Some(wait) = facts.picture_wait.filter(|_| facts.desktop) {
        return Some(wait_words(wait, facts.picture_mode, tr("Click it again to call it off")));
    }
    // The same before the press, in a headset too: a countdown that ends in "move the camera" is a picture missed.
    if camera.place_unknown && !facts.no_kit && matches!(camera.qr, CameraQr::Off) {
        return Some((tr("Move VRChat's camera a little").into(), tr("Orbiters then knows where a 3D picture starts.").into()));
    }
    match &camera.qr {
        CameraQr::NoPicture(how) => return Some((tr("VRChat's camera sends no picture to read").into(), how.clone())),
        CameraQr::Looking if facts.desktop => return Some((tr("Looking for a QR code…").into(), tr("Point the camera at it. Its page opens in your browser.").into())),
        CameraQr::Looking => return Some((tr("Looking for a QR code…").into(), tr("Point the camera at it. Its page opens above the camera.").into())),
        // Which way to move it, from where the code runs off the camera's picture (Request 18: Enzo saw a whole code in the world
        // while the camera's picture held a slice of it, and "cut by the edge" did not say what to do).
        CameraQr::Cut(side) => {
            use orbiters_n4n0::QrSide;
            return Some(match side {
                Some(QrSide::Left) => (tr("A QR code is cut off on the left").into(), tr("Move the camera a little to the left until all of the code shows.").into()),
                Some(QrSide::Right) => (tr("A QR code is cut off on the right").into(), tr("Move the camera a little to the right until all of the code shows.").into()),
                Some(QrSide::Top) => (tr("A QR code is cut off at the top").into(), tr("Move the camera a little up until all of the code shows.").into()),
                Some(QrSide::Bottom) => (tr("A QR code is cut off at the bottom").into(), tr("Move the camera a little down until all of the code shows.").into()),
                Some(QrSide::Around) => (tr("A QR code is larger than the picture").into(), tr("Move the camera back until all of the code shows.").into()),
                None => (tr("A QR code is cut by the edge").into(), tr("Move the camera so all of the code is in its picture.").into()),
            });
        }
        CameraQr::Unclear => return Some((tr("A QR code is in view").into(), tr("Hold the camera still and a little closer, facing the code.").into())),
        CameraQr::NotALink => return Some((tr("This code holds no web page").into(), tr("Only codes with a web link open here. Still looking…").into())),
        CameraQr::Pictures(how) => {
            use crate::controller::camera_tools::ByPicture;
            return Some(match how {
                ByPicture::Take => (tr("Take a picture of the code").into(), tr!("Press “{button}”. A picture with a web code goes to the Recycle Bin after.", button = tr("Take a picture"))),
                ByPicture::Reading => (tr("Reading your picture…").into(), tr("Its code is offered here before anything opens.").into()),
                ByPicture::NoCode => (tr("No QR code in that picture").into(), tr("It stays in your folder. Take another, closer to the code.").into()),
                ByPicture::NotALink => (tr("This code holds no web page").into(), tr("That picture stays in your folder. The next one is read too.").into()),
            });
        }
        CameraQr::Off => {}
    }
    // The Links button's read (batch 1215).
    match &camera.links {
        CameraLinks::Downloading(share) => return Some((tr!("Getting the text reader… {percent} %", percent = (share * 100.0).round() as u32), tr("Only the first time. The camera is read once it is here.").into())),
        CameraLinks::Reading => return Some((tr("Reading the text in view…").into(), tr("Hold the camera still for a moment.").into())),
        CameraLinks::Found(found) => {
            if let Some(picture) = camera.picture {
                return Some((tr(super::links_picker::PICTURE_TITLE).into(), tr(super::links_picker::fate_words(picture.fate)).into()));
            }
            let title = if found.len() == 1 { tr("A link in view").to_string() } else { tr!("{count} links in view", count = found.len()) };
            let how = if facts.desktop { tr("Pick it to open it in your browser.") } else { tr("Pick it to open it above the camera.") };
            return Some((title, how.into()));
        }
        CameraLinks::NoLink(0) => return Some((tr("No text in view").into(), tr("Point the camera at a link on a sign or a poster, then press again.").into())),
        CameraLinks::NoLink(_) => return Some((tr("No link in view").into(), tr("The text the camera sees holds no web address.").into())),
        CameraLinks::NoPicture(how) => return Some((tr("VRChat's camera sends no picture to read").into(), how.clone())),
        CameraLinks::Failed(why) => return Some((tr("The text could not be read").into(), why.clone())),
        CameraLinks::Off => {}
    }
    // Translating what the camera shows: what it does, in the status's words.
    if facts.translate.camera {
        if let Some(card) = crate::translate_words::camera_tile(&facts.translate).card {
            return Some(card);
        }
    }
    if facts.rec_stopping {
        return Some((tr("Stopping…").into(), tr("Saving the recording.").into()));
    }
    if facts.recording {
        return Some((tr!("Recording · {time}", time = clock(facts.recording_seconds.unwrap_or(0))), tr("Walk around with the camera. Stop when you are done.").into()));
    }
    if camera.video_state != crate::state::VideoRecState::Idle {
        match camera.video_state {
            crate::state::VideoRecState::Stopping => return Some((tr("Stopping…").into(), tr("Saving your video.").into())),
            crate::state::VideoRecState::Starting if camera.video_switched_stream => {
                return Some((tr("Starting…").into(), tr("Turning on VRChat's camera stream for this recording.").into()));
            }
            crate::state::VideoRecState::Recording if camera.video_audio_fallback => {
                return Some((
                    tr!("Recording · {time}", time = clock(camera.video_seconds as u32)),
                    tr("Per-app sound isn't available on this Windows version: this video has no game sound.").into(),
                ));
            }
            crate::state::VideoRecState::Recording if camera.video_switched_stream => {
                return Some((
                    tr!("Recording · {time}", time = clock(camera.video_seconds as u32)),
                    tr("Orbiters turned on VRChat's camera stream for this recording.").into(),
                ));
            }
            _ => {}
        }
    }
    match &camera.demo {
        Some(DemoSwitch::Busy) => return Some((tr("Switching to the demo avatar…").into(), tr("3D pictures work as soon as VRChat has loaded it.").into())),
        Some(DemoSwitch::Done) => return Some((tr("You wear the demo avatar").into(), tr("3D pictures work now.").into())),
        Some(DemoSwitch::Failed(why)) if facts.no_kit => return Some((tr("The demo avatar could not be put on").into(), why.clone())),
        _ => {}
    }
    facts.no_kit.then(no_kit_words)
}

/// The camera's words: a pill against the tiles' side, its second line on two rows where one does not hold it; nothing over the camera.
/// `side`: against the rect's right (Some(true)) or left (Some(false)) edge, or centred in it (None).
pub(super) fn draw_camera_words(p: &Painter, rect: Rect, first: &str, second: &str, side: Option<bool>) {
    let big = look::font(13.5, weight::BOLD);
    let room = rect.width() - 24.0;
    let first = fit(p, first, &big, room);
    let mut job = egui::text::LayoutJob::simple(second.to_string(), look::font(12.0, weight::MEDIUM), look::muted(), room);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('\u{2026}');
    let said = p.layout_job(job);
    let width = p.layout_no_wrap(first.clone(), big.clone(), Color32::WHITE).size().x.max(if second.is_empty() { 0.0 } else { said.size().x }) + 24.0;
    let high = if second.is_empty() { 30.0 } else { 28.0 + said.size().y };
    let left = match side {
        Some(true) => rect.right() - width,
        Some(false) => rect.left(),
        None => rect.center().x - width / 2.0,
    };
    let pill = Rect::from_min_size(pos2(left, rect.top()), vec2(width, high));
    p.tile_filled(pill, look::radius(look::RADIUS + 2.0), look::panel());
    if second.is_empty() {
        p.text(pill.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, first, big, look::label());
        return;
    }
    p.text(pill.left_top() + vec2(12.0, 14.0), Align2::LEFT_CENTER, first, big, look::label());
    p.galley(pill.left_top() + vec2(12.0, 23.0), said, look::muted());
}

/// A 3D picture's button: says "3D picture" on itself, a 3D badge on its icon, and what of. Under way, it is the countdown.
#[allow(clippy::too_many_arguments)]
/// A picture button's outline off the ring: a pill in the gallery's thin row (as its neighbours Record and the filter), a row's squircle as a tile.
pub(super) fn picture_button_radius(rect: Rect) -> egui::CornerRadius {
    if rect.height() < 60.0 { look::radius(rect.height() / 2.0) } else { look::radius(look::ROW_RADIUS) }
}

/// The glyph of the wing's chip that copies what plays's link: a copy, never the site's mark (batch 1213).
pub const PLAYING_CHIP_GLYPH: &str = icons::COPY;

pub(super) fn picture_button(p: &Painter, zone: Zone, shape: Shaped, rect: Rect, mode: PhotoMode, facts: &Facts, hovered: bool, pressed: bool) {
    let mine = facts.picture_mode == Some(mode);
    let busy = facts.countdown.is_some() || facts.picture_flying;
    let lit = mine && busy;
    let dim = (busy && !mine) || facts.no_kit;
    match shape.ring {
        Some((ring, center)) => {
            if lit {
                p.rect_filled(rect, 0.0, look::accent());
            } else if facts.no_kit {
                // Not to be had here: never lit as a live button when pointed (round 10's judges), a quiet outline that says it is the one pointed at.
                let tint = cell_tint(Action::Pictures);
                ring_fill(p, ring, center, 0.0, tint);
                if hovered {
                    cell_edge(p, ring, center, 2.0, theme::fg_3());
                } else {
                    ring_rim(p, ring, center, false, tint);
                }
            } else {
                let tint = cell_tint(Action::Pictures);
                ring_fill(p, ring, center, if pressed { 1.0 } else if hovered { 0.8 } else { 0.0 }, tint);
                ring_rim(p, ring, center, hovered, tint);
            }
        }
        None => {
            // Lit in its own outline: the thin row's pill, a tile's squircle. Unlit it draws its own surface below, in that same outline: a tile's back under it
            // had another corner, and its accent ring showed round the pill when pointed (batch 1213, the owner's picture of the gallery's head).
            if lit {
                p.tile_filled(rect, picture_button_radius(rect), look::accent());
            }
        }
    }
    let (ink, label) = if lit {
        (look::on_accent(), look::on_accent())
    } else if dim {
        (theme::fg_4(), theme::fg_4())
    } else {
        (look::label(), look::label())
    };
    let Some((ring, center)) = shape.ring else {
        // On the sheet, a coloured tile as All tools': the two kinds of picture told apart, as on the app's own 3D capture page. In the gallery's
        // thin row, its icon alone is: what is under it comes first.
        let tint = if mode == PhotoMode::People { theme::VIOLET } else { look::accent() };
        // One outline for its rest, its hover and its press (batch 1213: the gallery's thin row was a pill with a row's squircle ring over it when pointed).
        let radius = picture_button_radius(rect);
        if !lit && rect.height() < 60.0 {
            p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { theme::alpha(look::tile(), 0.7) });
            if hovered {
                p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(1.5, tint), egui::StrokeKind::Middle);
            }
        } else if !lit {
            p.tile_filled(rect, radius, theme::mix(look::tile(), tint, if pressed { 0.28 } else if hovered { 0.22 } else if dim { 0.04 } else { 0.14 }));
            if hovered {
                p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(1.5, tint), egui::StrokeKind::Middle);
            }
        }
        if rect.height() < 60.0 {
            let glyph = if mode == PhotoMode::People { icons::USERS } else { icons::IMAGE };
            let words = match facts.countdown.filter(|_| mine) {
                Some(seconds) => tr!("3D picture in {seconds}", seconds = seconds),
                None if mine && facts.picture_flying => tr("Flying\u{2026}").to_string(),
                None if mine && facts.picture_wait.is_some() => tr("Press to call it off").to_string(),
                None if mode == PhotoMode::People => tr("3D picture of people").to_string(),
                None => tr("3D picture of this world").to_string(),
            };
            widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), glyph, 22.0, if lit || dim { ink } else { theme::mix(tint, Color32::WHITE, 0.2) });
            let font = look::font(15.5, weight::SEMIBOLD);
            p.text(pos2(rect.left() + 48.0, rect.center().y), Align2::LEFT_CENTER, fit(p, &words, &font, rect.width() - 56.0), font, label);
            return;
        }
        let at = pos2(rect.left() + 44.0, rect.center().y);
        let x = rect.left() + 84.0;
        let room = rect.right() - x - 8.0;
        if mine {
            if let Some(seconds) = facts.countdown {
                text(p, at, Align2::CENTER_CENTER, &seconds.to_string(), 44.0, weight::BOLD, ink);
                text(p, pos2(x, rect.center().y), Align2::LEFT_CENTER, tr("3D picture in"), 20.0, weight::BOLD, ink);
                return;
            }
            if facts.picture_flying {
                widgets::icon(p, at, icons::CUBE, 36.0, ink);
                text(p, pos2(x, rect.center().y), Align2::LEFT_CENTER, tr("Flying…"), 20.0, weight::BOLD, ink);
                return;
            }
        }
        let (glyph, of) = if mode == PhotoMode::People { (icons::USERS, tr("of people")) } else { (icons::IMAGE, tr("of this world")) };
        let of = if facts.no_kit {
            if mode == PhotoMode::People { tr("of people, needs the kit") } else { tr("of this world, needs the kit") }
        } else if facts.picture_wait.is_some() && mine {
            tr("press to call off")
        } else {
            of
        };
        p.tile_filled(Rect::from_center_size(at, Vec2::splat(56.0)), look::radius(14.0), theme::alpha(tint, 0.22));
        widgets::icon(p, at, glyph, 32.0, if dim { theme::fg_4() } else { tint });
        if facts.no_kit {
            let lock = at + vec2(18.0, 16.0);
            p.circle_filled(lock, 12.0, look::opaque());
            widgets::icon(p, lock, icons::LOCK_SIMPLE, 15.0, theme::fg_2());
        } else {
            badge(p, at, 34.0, if dim { theme::ink_600() } else { look::accent() }, look::on_accent());
        }
        text(p, pos2(x, rect.center().y - 12.0), Align2::LEFT_CENTER, tr("3D picture"), 20.0, weight::BOLD, label);
        let small = look::font(15.0, weight::MEDIUM);
        p.text(pos2(x, rect.center().y + 14.0), Align2::LEFT_CENTER, fit(p, of, &small, room), small, if dim { label } else { look::muted() });
        return;
    };
    let middle = ring.middle();
    if mine {
        if let Some(seconds) = facts.countdown {
            curved(p, center, ring.outer - 11.0, middle, tr("3D picture in"), 11.5, weight::BOLD, ink, false);
            text(p, center + zones::polar(ring.inner + 22.0, middle), Align2::CENTER_CENTER, &seconds.to_string(), 26.0, weight::BOLD, ink);
            return;
        }
        if facts.picture_flying {
            widgets::icon(p, center + zones::polar(ring.inner + 18.0, middle), icons::CUBE, 24.0, ink);
            curved(p, center, ring.outer - 12.0, middle, tr("Flying…"), 12.0, weight::BOLD, ink, false);
            return;
        }
    }
    // Its own name whatever it needs: two cells both saying what they lack could not be told apart. A lock on its icon says it is not to be had here.
    let (glyph, of) = if mode == PhotoMode::People { (icons::USERS, tr("3D people")) } else { (icons::IMAGE, tr("3D world")) };
    let of = if facts.picture_wait.is_some() && mine && !facts.no_kit { tr("Call it off") } else { of };
    let (at, size) = cell_icon(ring, center);
    let label = if facts.no_kit { theme::fg_2() } else { label };
    widgets::icon(p, at, glyph, size * 0.9, if facts.no_kit { theme::fg_3() } else if lit || dim { ink } else if hovered { Color32::WHITE } else { theme::mix(look::accent(), Color32::WHITE, 0.3) });
    // A lock that reads as one at a glance, without pointing: beside the icon along the ring, where neither the icon nor its key cap is (round 12's judges found it
    // over both, the 7 and 8 hidden).
    if facts.no_kit {
        let mid = ring.middle();
        let lock = center + zones::polar(ring.inner + 30.0, mid) + zones::polar(26.0, mid + 90.0);
        p.circle_filled(lock, 11.5, look::opaque());
        p.circle_stroke(lock, 11.5, Stroke::new(1.5, theme::fg_3()));
        widgets::icon(p, lock, icons::LOCK_SIMPLE, 15.0, theme::fg());
    }
    curved(p, center, ring.outer - 11.5, middle, of, CELL_WORDS - 1.0, weight::BOLD, label, true);
    if facts.key_caps {
        digit(p, zone, ring, center);
    }
}
