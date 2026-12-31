//! Panel layout and hit-item construction for Quick Menu, Wheel, Camera, Head, and Sheets.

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

/// Whether a part that shows only while it has something to do has it now ([`Zone::only_while_needed`]).
pub fn needed(zone: Zone, facts: &Facts) -> bool {
    if facts.no_camera() && zone.needs_the_camera_s_frames() {
        return zone == Zone::CameraCaption;
    }
    if let Some(needed) = camera_cluster::needed(zone, facts) {
        return needed;
    }
    let camera = &facts.camera;
    match zone {
        // The headset's (batch 1206); Record is the desktop's column's alone, behind the timer's "…" in a headset.
        Zone::CameraLength | Zone::CameraLeftHand | Zone::CameraReposition | Zone::CameraRightHand | Zone::CameraDrag => !facts.desktop,
        Zone::CameraClose => !facts.desktop || (cfg!(target_os = "macos") && facts.mac),
        Zone::CameraRecord => facts.desktop,
        Zone::WheelStop | Zone::QmStop => stop_shown(facts),
        // In a headset, on Windows (batch 1214): what Quit everything closes is SteamVR's and VRChat's there.
        Zone::QmQuit => quit_shown(facts),
        Zone::QmUpdate => update_shown(facts),
        // Where Stop is: never while a recording runs (the capture being made is not one to share yet).
        Zone::QmShare => facts.share_here.is_some() && !stop_shown(facts),
        Zone::CameraAct => line_up_shown(facts),
        // Only while the avatar worn is known to have no capture kit (batch 1209); not while it is unknown.
        Zone::CameraKitDemo | Zone::CameraKitAdd => facts.no_kit,
        Zone::CameraScan => camera.qr != CameraQr::Off,
        // In a headset: on the desktop VRChat's whole window is read by the desktop's Translation.
        // On the desktop too where VRChat's window can be read (batch 1206): the panel's own picture is read there.
        Zone::CameraTranslate => !facts.desktop || orbiters_core::here::HERE.window_text,
        // Not where the tiles are locked (no capture kit), as their length.
        Zone::CameraTimer => !facts.no_kit,
        // While the timer counts, and while a picture of people flies (hold still); in a headset, where no page lies over the camera's top edge.
        Zone::CameraCount => count_shown(facts) && !facts.desktop && camera.web.is_none() && !camera.framing_open && !camera.share.as_ref().is_some_and(|s| s.chooser.is_some()),
        Zone::CameraLineUp => camera.line_up == LineUp::On && !facts.desktop,
        Zone::CameraPattern => camera.reposition == Some(crate::overlay::orbit::camera_reposition::Shown::Measuring) && !facts.desktop && crate::overlay::orbit::camera_reposition::PATTERN_UP.load(std::sync::atomic::Ordering::Relaxed),
        Zone::CameraWebBar | Zone::CameraWeb => camera.web.is_some(),
        // One of the two places, by where the camera is.
        Zone::CameraShare => camera.share.is_some() && !facts.desktop,
        Zone::CameraShareDesk => camera.share.is_some() && facts.desktop && !camera.framing_open,
        // Never with a code's page: they take the same place.
        Zone::CameraChooser => camera.web.is_none() && camera.share.as_ref().is_some_and(|s| s.chooser.is_some()),
        Zone::CameraVideo | Zone::CameraFirstPerson => camera.can_record(),
        Zone::CameraFraming => camera.video_state == crate::state::VideoRecState::Idle,
        Zone::CameraFramingPicker => camera.video_state == crate::state::VideoRecState::Idle && camera.framing_open && camera.web.is_none() && !camera.share.as_ref().is_some_and(|s| s.chooser.is_some()),
        // The links read, until one is picked or they are put away; never with a code's page, the friends' chooser or the framing picker
        // (they take the same place), nor on a screen over the share buttons.
        Zone::CameraLinkList => {
            matches!(camera.links, CameraLinks::Found(_)) && camera.web.is_none() && !camera.framing_open && !camera.share.as_ref().is_some_and(|s| s.chooser.is_some())
                && !(facts.desktop && camera.share.is_some())
        }
        Zone::CameraGuide => camera.framing.is_active(),
        _ => true,
    }
}

/// What the timer's chip says, pointed at: what it does now, and what a press makes it.
pub(super) fn timer_words(timer: u32) -> (String, String) {
    let timers = orbiters_n4n0_core::menu::TIMERS;
    let next = timers[(timers.iter().position(|t| *t == timer).unwrap_or(0) + 1) % timers.len()];
    let now = if timer == 0 { tr("3D pictures start at once").to_string() } else { tr!("3D pictures start after {seconds} s", seconds = timer) };
    let then = if next == 0 { tr("Press for no timer.").to_string() } else { tr!("Press for {seconds} s: time to take a pose before the camera flies.", seconds = next) };
    (now, then)
}

/// The large count over the camera has something to say: the timer's seconds, or hold still as a picture of people is taken.
pub fn count_shown(facts: &Facts) -> bool {
    facts.countdown.is_some() || (facts.picture_flying && facts.picture_mode == Some(PhotoMode::People))
}

/// What the demo avatar's tile beside the locked 3D pictures does now (batch 1209): puts it on, nothing while it switches. Where it cannot
/// be put on now (greyed), a press is refused where it is handled and pointed at it says why.
pub fn kit_demo_action(facts: &Facts) -> Action {
    match facts.camera.demo {
        Some(DemoSwitch::Busy) => Action::Idle,
        _ => Action::DemoAvatar,
    }
}

/// The two tiles beside the locked 3D pictures (batch 1209): the public demo avatar, and N4N0 added to one's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kit {
    Demo,
    Add,
}

/// Their words, and what the 3D pictures say where the avatar has no kit (the same ways, named alike everywhere).
pub const WEAR_THE_DEMO_AVATAR: &str = mark("Wear the demo avatar");
pub const ADD_N4N0_TO_MY_AVATAR: &str = mark("Add N4N0 to my avatar");
pub const ADD_N4N0_OPENS: &str = mark("Opens Orbiters - N4N0 on your desktop at Unity projects, ready to add N4N0 to the avatar you wear.");
pub const KIT_NEEDED: &str = mark("Needs the capture kit: wear the demo avatar, or add N4N0 to your avatar.");
pub const KIT_WAYS: &str = mark("3D pictures need it: wear the demo avatar, or add N4N0 to your avatar.");
pub const DEMO_NOT_NOW: &str = mark("Not now: VRChat needs to be running, with no recording under way.");
/// Said once Add N4N0 to my avatar was pressed: in a headset the window cannot be seen.
pub const OPENED_ON_DESKTOP: &str = mark("Opened on your desktop");
pub const OPENED_ON_DESKTOP_WHY: &str = mark("Orbiters - N4N0 shows your Unity projects there, with the dialog that adds N4N0 to your avatar.");

/// Lining up takes that line when nothing else does: in a headset, with no share row or code's page up (under way, whatever else).
pub(super) fn line_up_shown(facts: &Facts) -> bool {
    let camera = &facts.camera;
    // Batch 1206: where Reposition can measure, the round button over the camera does it, and the line stays away (it lay on VRChat's
    // "Behavior" button); lining up by hand is offered there when Reposition cannot measure, or missed.
    let reposition_does_it = crate::overlay::orbit::camera_reposition::MEASURES && camera.reposition.is_some_and(|s| !matches!(s, crate::overlay::orbit::camera_reposition::Shown::Missed(_)));
    !facts.desktop && (camera.line_up == LineUp::On || (camera.line_up == LineUp::Again && !reposition_does_it && camera.share.is_none() && camera.web.is_none()))
}

/// The line-up button in a line `w` x `h` units: as wide as its words need in any language, at the line's end nearest the camera's middle (its
/// left end with the tiles on the left, where the line lies right of the middle; mirrored, its right end).
pub(super) fn line_up_pill(w: f32, h: f32, right: bool) -> Rect {
    line_up_at(LINE_UP_WIDE.min(w), 0.0, w, h, right)
}

/// A `wide` button `from` the line's near end, in a line `w` x `h` (mirrored on the right).
pub(super) fn line_up_at(wide: f32, from: f32, w: f32, h: f32, right: bool) -> Rect {
    if right { r(w - from - wide, 0.0, wide, h) } else { r(from, 0.0, wide, h) }
}

/// The line-up buttons in the line under VRChat's buttons: the full one while it is a guess, a round one as tall as the line once it is known
/// (an icon alone: quiet, never wider than one of VRChat's own buttons), Done and Reset while lining up.
pub(super) fn line_up_items(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let right = facts.camera.on_the_right;
    // Reposition missed (batch 1206: Reposition itself is the cluster's round button): lining up by hand, an icon alone (what it does is said
    // when pointed at), small enough to keep off VRChat's buttons.
    if facts.camera.reposition.is_some() && facts.camera.line_up == LineUp::Again {
        return vec![Item { action: Action::CameraLineUp, rect: line_up_at(h, 0.0, w, h, right), look: Look::CameraLineUp }];
    }
    match facts.camera.line_up {
        LineUp::Again => vec![Item { action: Action::CameraLineUp, rect: line_up_at(h, 0.0, w, h, right), look: Look::CameraLineUp }],
        LineUp::On => vec![
            Item { action: Action::CameraLineUp, rect: line_up_at(LINE_UP_DONE, 0.0, w, h, right), look: Look::CameraLineUp },
            Item { action: Action::CameraLineUpReset, rect: line_up_at((w - LINE_UP_DONE - 8.0).min(LINE_UP_WIDE), LINE_UP_DONE + 8.0, w, h, right), look: Look::CameraLineUpReset },
        ],
        LineUp::Hidden => Vec::new(),
    }
}

/// How wide the line-up button is, in the panel's units: room for "Aligner" or "揃える" and the icon, at the caption's size.
pub(super) const LINE_UP_WIDE: f32 = 132.0;
/// Done, while lining up; Reset takes the rest of the line beside it.
pub(super) const LINE_UP_DONE: f32 = 112.0;

/// A recording runs, or is starting or stopping: a Stop is in reach (Enzo, F13). Not a 3D picture's short flight, which has its own way to call it off.
pub fn stop_shown(facts: &Facts) -> bool {
    facts.recording || facts.rec_starting || facts.rec_stopping
}

/// Something to point at on a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub action: Action,
    pub rect: Rect,
    pub look: Look,
}

/// Which of Advanced calibration's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationAsk {
    Check,
    LineUp,
    Timings,
}

/// What an item is drawn as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// A thing on our own wheel, and a button under our own Quick Menu ([`before_draw`]).
    BeforePlace(crate::overlay::orbit::before::Pick),
    BeforeButton(crate::overlay::orbit::before::Pick),
    /// The headset's camera cluster (batch 1206): a round button, an arc's backing with its name, a chip of an arc.
    CameraOrb(camera_cluster::Orb),
    CameraArc(camera_cluster::Arc),
    CameraChip(camera_cluster::Chip),
    /// A 3D picture's button on its tile ([`TileAct`]).
    TileAct(usize, TileAct),
    /// A microphone and how much it hears; `None`: the one that follows VRChat's, or Windows' default.
    MicTile(Option<usize>),
    /// Under "N4N0 hears nothing": the microphone that does, or the way to choose one.
    TalkMic,
    /// Opens the page of microphones, from Settings.
    MicsOpen,
    /// Settings' way to the FPS booster's page (batch 1202: out of All tools).
    BoosterOpen,
    /// The settings sheet's Advanced calibration (batch 1227 D round 3): the calibration check's button, the one that asks for lining the
    /// camera's tools up, or the 3D picture timings' switch (batch 1229).
    CalibrationAsk { ask: CalibrationAsk },
    /// Copy link, in the accent, or Drop link.
    PlayingLink { copy: bool },
    /// The head's way back.
    HeadBack,
    /// VR settings: a button, or a switch ([`space_sheet`]).
    SpaceButton { icon: &'static str, label: &'static str, main: bool },
    SpaceChoice { label: &'static str, on: bool },
    SpaceSwitch(bool),
    /// One of the two ways of calibrating ([`crate::vr_space::ways`]), and the avatar's fitting before them.
    SpaceWay(usize),
    SpaceFit,
    /// A smoothing slider.
    SmoothingBar(Smoothed),
    /// A stop of the FPS booster's slider.
    BoosterCell(orbiters_booster::Level),
    /// What plays in a strip's tile: its picture, its play or pause.
    PlayingSmall,
    /// Hides these parts, in so many words.
    HideWord,
    /// Whether captures show small or around the person.
    SmallView,
    /// One choice of what the gallery shows.
    Filter(GalleryFilter),
    /// A picture of the gallery, as large as the page.
    BigPicture(usize),
    /// To the picture after this one, or before.
    Step(bool),
    /// The capture opened, in Orbiters' own 3D viewer: the next step from its live 3D on the sheet.
    SeeInApp,
    /// Share, for the capture turning on the sheet.
    ShareOpened,
    /// Now playing's play or pause, with its word.
    PlayButton,
    /// A video of Media playing on the sheet: its picture on a dark stage, what it is doing over it; a press plays or pauses it.
    ClipView,
    /// The video's play, pause or play again, with its word.
    ClipPlay,
    /// Where the video is, pressed or dragged along its whole width; its time beside it.
    ClipSeek,
    /// The video's own sound, pressed or dragged along its whole width.
    ClipVolume,
    /// The full-screen button in the 3D view's corner.
    FullView,
    /// A cell of the ring: its icon over its label.
    Cell { icon: &'static str, label: &'static str, badge: bool },
    /// A small heading over a group of a sheet's tiles.
    Heading(&'static str),
    /// A YouTube result.
    Video(usize),
    /// A small button on a YouTube result: its link, the `n`-th's, or dropping it.
    VideoCopy(usize),
    VideoDrop,
    /// "Play on hand player" on the `n`-th result.
    VideoPlay(usize),
    /// "Play on hand player" on History's row `n` (a YouTube video).
    HistoryPlay(usize),
    /// YouTube's History button (on its results, before the search; on its search N4N0's menu's page has it), and History's
    /// page: its way back, a video's row, its Copy link and Drop in world ([`history_sheet`]).
    HistoryButton,
    HistoryBack,
    /// Social ([`social_sheet`]): a row of its list, a person of the room, the open one's buttons, what a message goes with (an
    /// invite: `true`), the composer's field, microphone, Send, picture and the picture joined, a key of the page's keyboard; All
    /// tools' live tile and a face on it; the quick menu's row: a face, More, the field, its microphone.
    SocialRow(usize),
    SocialWorld,
    SocialPerson(usize),
    SocialButton(SocialButton),
    SocialWith(bool),
    SocialField,
    /// The search over the people and its clear button.
    SocialFind,
    SocialFindClear,
    SocialMic,
    SocialSend,
    SocialAttach,
    SocialAttached,
    SocialKeyCap(char),
    SocialLive,
    SocialLiveFace(usize),
    /// A message's press area, the row of the message pressed (Copy, Report…, ×), the report's reason, its Include, its Send / Cancel.
    SocialBubble(usize),
    SocialAct(u8),
    SocialReasonPill(usize),
    SocialIncludeToggle,
    SocialReportButton(bool),
    SocialHeatmapStrip,
    SocialHeatmapCollapse,
    /// "Only friends with N4N0" under Social's search (batch 1213).
    SocialWithN4n0,
    SocialHeatmapPeriod(orbiters_core::presence_history::Period),
    /// "Want to play with you" (batch 1211): button under the 5 head actions, subtle stop circle, grid avatar, hover `×`.
    SocialPlayButton,
    SocialPlayStop,
    SocialPlayTile(usize),
    SocialPlayDismiss(usize),
    WingSocialFace(usize),
    WingSocialMore,
    WingSocialField,
    WingSocialMic,
    /// The avatar gun's picker ([`avatar_gun_sheet`]): an avatar's tile, Try again, Connect VRChat.
    AvatarGunTile(usize),
    AvatarGunRetry,
    AvatarGunConnect,
    /// The status sheet's buttons ([`status_sheet`]): Open on your computer, or (true) Retry.
    StatusButton(bool),
    /// One of the footprint sheet's tabs ([`footprint_sheet`]).
    FootprintView(Option<crate::live_graph::LiveView>),
    /// The footprint sheet's Turn off beside a row's reason line ([`footprint_sheet`]).
    FootprintOff(crate::footprint_view::TurnOff),
    /// Public Avatars ([`public_avatars_sheet`]): an avatar's tile, the search field, a chip, a key, a button (its action
    /// says which).
    PublicAvatarTile(usize),
    PublicAvatarField,
    PublicAvatarChip,
    PublicAvatarKey,
    PublicAvatarButton,
    HistoryRow(usize),
    HistoryCopy(usize),
    HistoryDrop(usize),
    /// Where in what plays this is, to press and drag along when the app lets it.
    Timeline,
    /// The bar that shows where in a list this is, and takes the pointer.
    ScrollBar,
    /// Hides the 3D view.
    HideView,
    /// The back button of YouTube's results.
    Back,
    /// The one button that talks to N4N0.
    TalkButton,
    /// Starting the conversation over.
    /// Yes, or No, to what N4N0 asks (REQUEST20 6).
    AskAnswer(bool),
    RetryTurn,
    /// A card's button under an answer.
    TalkCard(usize, usize),
    /// Actions, or Conversation: what Ask N4N0's page shows.
    /// A world the person was in: its picture, name and last time.
    Visit(usize),
    /// Takes everything away for a moment, or brings it back.
    PeekWord,
    /// The head's way to VRChat's own menus: a round button beside its close.
    HeadPeek,
    /// All tools' way to arrange it, in its head.
    HeadArrange,
    /// While it is arranged: the look, Undo and Done there, with their words or their signs alone.
    HeadDo { does: ArrangeDo, named: bool },
    /// A part of a widget of an arranged All tools ([`super::all_tools`]).
    Widget(all_tools::Piece),
    /// Free space shortcut pill floating above the page's top-right edge beside the status chip (`Zone::SheetCorner`).
    /// `compact` draws the broom icon alone (when nothing is freeable or the line is narrow).
    FreeSpacePill { compact: bool },
    /// The bug, leftmost over every page: "Report a problem", and its page's controls ([`super::problem_sheet`]).
    ProblemPill,
    ProblemWhat(crate::problem_report::What),
    ProblemField,
    ProblemMic,
    ProblemPicture,
    ProblemSend,
    ProblemAgain,
    ProblemKey(char),
    /// The first-person video's button left of Free space ([`RecordPill`]).
    RecordPill,
    /// The videos' microphone (batch 1246): on the camera's Video tile, and beside the record button above the pages.
    VideoMic,
    /// Controls inside [`Sheet::FreeSpace`].
    FreeSpaceTab(FreeSpaceTab),
    FreeSpaceButton(FreeSpaceBtn),
    FreeSpaceRow(usize),
    FreeSpaceCapturesToggle,
    FreeSpaceAge(u32),
    FreeSpaceCapture(usize),
    FreeSpaceFolder(usize),
    /// One of the tools, in a sheet's head: from any sheet to any other, with or without the wing.
    /// One of the six tools along a sheet's head, the same on every page ([`tab_row`]): `named` with its name after its icon at `size`, else its icon alone; `on`, lit.
    HeadTab { icon: &'static str, label: &'static str, on: bool, named: bool, size: f32 },
    /// One of two ways, on the sheet of settings.
    Choice { icon: &'static str, label: &'static str, on: bool },
    /// One of two ways of a row of the sheet of settings, in the track they share (batch 1213).
    Segment { icon: &'static str, label: &'static str, on: bool },
    /// The sound device chosen for VR.
    SoundName,
    LanguageName,
    PageSizeName,
    /// The language Translation writes in.
    TranslateTarget,
    /// Translation's On, saying how starting goes on itself (batch 1203).
    TranslateOn,
    /// A colour to choose, one of [`SWATCHES`], and the bar of all of them.
    Swatch(usize),
    HueBar,
    /// The closing effects' page ([`super::closing_sheet`]), and the way to it.
    ClosingChoice { effect: orbiters_core::settings::ClosingEffect, on: bool },
    FireSwatch(usize),
    ClosingOpen,
    /// Over the Instances sheet's rows: what they offer, once.
    VisitHead,
    /// Where the Invite me of the instance the person is in would be.
    HereNow,
    /// A button to a world's instance: 0 the last time and the main one, else one of the times before.
    Chip { group: usize, visit: usize },
    /// A world's star on the Instances sheet.
    VisitStar(usize),
    /// The list a star opened: its ground (the page under it dimmed), its card, its lists, the way out of the favorites ([`favorite_items`]).
    FavoriteVeil,
    FavoriteCard,
    FavoriteList(usize),
    FavoriteRemove,
    /// A tile as VRChat's: its icon over its label, edged.
    Tile { icon: &'static str, label: &'static str, badge: bool },
    /// One of the main features on All tools: large, in its colour, with what it does.
    Hero { icon: &'static str, label: &'static str, line: &'static str, badge: bool, tint: Color32 },
    /// An accessory on All tools: an icon and a name, what it does in the head when pointed at.
    Small { icon: &'static str, label: &'static str, tint: Color32 },
    /// What plays on All tools: its picture, its names and where it is. Its controls are items of their own.
    NowPlaying,
    /// A 3D picture's button.
    Picture(PhotoMode),
    /// A recent capture, the `n`-th.
    Capture(usize),
    /// A recording on the Pictures sheet: how to start one (beside VRChat's camera), and its Stop while it runs.
    Record,
    /// Stop with a recording's clock; Stopping once pressed.
    Stop,
    /// A tile beside VRChat's camera: a 3D picture, Record, the QR code.
    CameraPicture(PhotoMode),
    /// The 3D pictures' length on a 3D tile: 1, 4 or 8 s, the next one when pressed.
    CameraLength(PhotoMode),
    /// The timer over the camera's column.
    CameraTimer,
    /// The timer's seconds, large, over the camera.
    CameraCount,
    CameraRecord,
    /// Quick normal video recording (.mp4) tile on desktop.
    CameraVideo,
    /// "Record 1st person video", the same tile for the other video.
    CameraFirstPerson,
    /// Framing guide pill beside the timer on desktop.
    CameraFraming,
    /// Active framing guide overlay drawn over VRChat's camera viewfinder.
    CameraGuide,
    /// Framing guide picker card and controls.
    FramingCard,
    FramingNone,
    FramingChoice(orbiters_core::video::FramingGuide),
    FramingCropToggle,
    CameraQr,
    /// The Links chip on the QR code's tile, on a screen (batch 1215).
    CameraLinks,
    /// The links' card and one of its rows.
    LinksCard,
    LinkRow(usize),
    /// Under a picture's links: where that picture goes, and "Keep the picture".
    LinksPicture,
    PictureKeep,
    /// The Translate tile by VRChat's camera (batch 1130 M round 10).
    CameraTranslate,
    /// The two tiles beside the locked 3D pictures while the avatar has no capture kit (batch 1209).
    CameraKit(Kit),
    /// The same place's button that lines the tools up with VRChat's camera, or ends that.
    CameraLineUp,
    /// Beside Done while lining up: Reset.
    CameraLineUpReset,
    /// Reposition's markers, while it measures.
    Pattern,
    /// Corners round the camera's picture while it looks for a code.
    Scan,
    /// Corners round where we have the camera's picture while they are lined up by hand: they are what is dragged.
    LineUp,
    /// The page's bar over the camera: its name and how it is going, its buttons; and the page.
    WebTitle,
    /// The share row's and the chooser's ([`share_sheet`]).
    ShareSlot(bool),
    ShareDismiss,
    /// The picture just taken, in 3D on the sheet.
    ShareSee,
    ShareMake(Make),
    ShareQuestion,
    /// "Share 3D capture" ([`share_here`]): the tile, its question, its two answers.
    ShareHere,
    ShareHereAsk,
    ShareHereNo,
    ShareHereYes,
    /// Its cross (batch 1201 B round 2).
    ShareHereClose,
    ShareCancel,
    ShareYes,
    ChooserBack,
    ChooserRow(usize),
    ChooserArrow(bool),
    ChooserSend,
    WebButton { icon: &'static str, label: &'static str },
    Web,
    /// No capture kit: one line saying where to add it, and a button there.
    AddKit,
    /// Previous instances' head: Connect VRChat, when only the person's own account can invite them.
    ConnectVrchat,
    /// Over one place's captures: their name, how many, and the way back to every picture.
    SetHead,
    /// What plays: the ring's cell or the wing's foot.
    Playing,
    /// A control of what plays.
    Transport(&'static str),
    /// The wing's Now playing's link chip: YouTube's mark, the link to the clipboard ([`playing_link_chip`]).
    PlayingChip,
    /// Fast walk's way back, on its tile ([`with_walk_back`]).
    WalkBack,
    /// All tools' corner: VRChat's servers, Orbiters' memory, Quit everything.
    QuitPill,
    /// The update button; its icon alone in the strip's first column.
    Update,
    /// Quit everything pressed once ([`quit_expand`]): its confirm, on the round button's spot, Cancel, and each stage of what closes.
    QuitConfirm,
    QuitCancel,
    QuitStage(crate::parts::quit_all::Stage),
    ServicePill,
    MemoryPill,
    /// Ask N4N0.
    Talk,
    /// The assistant's switch on the corner of Ask N4N0's tile (the tile's place, which the switch keeps clear of its icon).
    AssistantSwitch(Rect),
    /// The small close button.
    Close,
    /// Words about what is pointed at.
    Caption,
    /// Nothing drawn.
    Blank,
}

pub(super) const GAP: f32 = 6.0;
/// How wide Hide tiles is, of the wing's name's width.
pub(super) const HIDE_TILES: f32 = 122.0;

pub(super) fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// The items of a part of `size` units.
pub fn items(zone: Zone, size: Vec2, facts: &Facts) -> Vec<Item> {
    let (w, h) = (size.x, size.y);
    // On a screen a tile of the wing has a little of its backing round it ([`zones::WING_BLEED`]).
    let whole = if facts.desktop && zone.on_the_wing_backing() { r(0.0, 0.0, w, h).shrink(zones::WING_BLEED) } else { r(0.0, 0.0, w, h) };
    let cell = |action, icon, label, badge| vec![Item { action, rect: whole, look: Look::Cell { icon, label, badge } }];
    let tile = |action, icon, label, badge| vec![Item { action, rect: whole, look: Look::Tile { icon, label, badge } }];
    let transport_icon = if facts.music.as_ref().is_some_and(|m| m.1) { icons::PAUSE } else { icons::PLAY };
    if let Some(items) = camera_cluster::items(zone, w, h, facts) {
        return items;
    }
    match zone {
        Zone::WheelWorlds => cell(Action::Worlds, icons::GLOBE_HEMISPHERE_WEST, tr("Worlds in 3D"), true),
        Zone::WheelYouTube => cell(Action::Page(Target::YouTube), icons::YOUTUBE_LOGO, "YouTube", false),
        Zone::WheelPlaying => vec![Item { action: Action::PlayPause, rect: whole, look: Look::Playing }],
        Zone::WheelAll => cell(Action::All, icons::SQUARES_FOUR, tr("All tools"), false),
        Zone::WheelInstances => cell(Action::Page(Target::Instances), icons::CLOCK, tr("Instances"), false),
        // While a picture waits, this cell is what calls it off.
        Zone::WheelPictures => cell(if facts.picture_wait.is_some() { Action::Picture(facts.picture_mode.unwrap_or(PhotoMode::World)) } else { Action::Pictures }, icons::IMAGES, tr(MEDIA), false),
        Zone::BloomPeople => vec![Item { action: Action::Picture(PhotoMode::People), rect: whole, look: Look::Picture(PhotoMode::People) }],
        Zone::BloomWorld => vec![Item { action: Action::Picture(PhotoMode::World), rect: whole, look: Look::Picture(PhotoMode::World) }],
        Zone::BloomPrevious => vec![Item { action: Action::Previous, rect: whole, look: Look::Transport(icons::SKIP_BACK) }],
        Zone::BloomNext => vec![Item { action: Action::Next, rect: whole, look: Look::Transport(icons::SKIP_FORWARD) }],
        Zone::WheelCaption | Zone::QmCaption | Zone::CameraCaption => vec![Item { action: Action::Idle, rect: whole, look: Look::Caption }],
        // Enzo: what takes a picture or reads a code, at the camera that does it.
        Zone::CameraPeople | Zone::CameraWorld => {
            let mode = if zone == Zone::CameraPeople { PhotoMode::People } else { PhotoMode::World };
            let mut out = vec![Item { action: Action::Picture(mode), rect: whole, look: Look::CameraPicture(mode) }];
            // The length on the tile, pressed apart from it (on top: [`hit`] finds the last first). Not where the tile is locked.
            if !facts.no_kit {
                out.push(Item { action: Action::PictureLength, rect: length_chip(whole), look: Look::CameraLength(mode) });
            }
            out
        }
        Zone::CameraRecord => vec![Item { action: camera_record_action(facts), rect: whole, look: Look::CameraRecord }],
        Zone::CameraVideo => {
            let action = if facts.camera.video_of(false) == crate::state::VideoRecState::Stopping { Action::Idle } else { Action::CameraVideo };
            let mut out = vec![Item { action, rect: whole, look: Look::CameraVideo }];
            if facts.camera.mic.is_some() {
                out.push(Item { action: Action::VideoMic, rect: mic_chip(whole), look: Look::VideoMic });
            }
            out
        }
        Zone::CameraFirstPerson => {
            let action = if facts.camera.video_of(true) == crate::state::VideoRecState::Stopping { Action::Idle } else { Action::CameraFirstPerson };
            vec![Item { action, rect: whole, look: Look::CameraFirstPerson }]
        }
        Zone::CameraFraming => vec![Item { action: Action::CameraFraming, rect: whole, look: Look::CameraFraming }],
        Zone::CameraFramingPicker => framing_picker::picker_items(w, h, facts),
        Zone::CameraGuide => vec![Item { action: Action::Idle, rect: whole, look: Look::CameraGuide }],
        // It looks for a code around the camera itself, and stops: no page of its own (Enzo, F17).
        Zone::CameraQr => vec![Item { action: Action::CameraQr, rect: whole, look: Look::CameraQr }],
        // On a screen a tile of its own under the QR code's (batch 1215); a headset's is `camera_cluster::items`.
        Zone::CameraLinks => vec![Item { action: Action::CameraLinks, rect: whole, look: Look::CameraLinks }],
        // A headset uses camera_cluster::items. On a Mac the window has its own Close.
        #[cfg(target_os = "macos")]
        Zone::CameraClose if facts.mac => vec![Item { action: Action::CameraDismiss, rect: whole, look: Look::Close }],
        Zone::CameraClose => Vec::new(),
        Zone::CameraLinkList => links_picker::picker_items(w, h, facts),
        Zone::CameraTranslate => vec![Item { action: Action::Set(Pick::Translate(TranslatePick::Camera(!facts.translate.camera))), rect: whole, look: Look::CameraTranslate }],
        // One small button, not a bar. (The demo avatar's button that was here is a tile beside the 3D pictures since batch 1209.)
        Zone::CameraAct if line_up_shown(facts) => line_up_items(w, h, facts),
        Zone::CameraAct => Vec::new(),
        Zone::CameraKitDemo => vec![Item { action: kit_demo_action(facts), rect: whole, look: Look::CameraKit(Kit::Demo) }],
        Zone::CameraKitAdd => vec![Item { action: Action::AddKit, rect: whole, look: Look::CameraKit(Kit::Add) }],
        Zone::CameraScan => vec![Item { action: Action::Idle, rect: whole, look: Look::Scan }],
        Zone::CameraTimer => vec![Item { action: Action::PictureTimer, rect: whole, look: Look::CameraTimer }],
        // A headset's alone (batch 1206, `camera_cluster::items`).
        Zone::CameraLength | Zone::CameraLeftHand | Zone::CameraReposition | Zone::CameraRightHand | Zone::CameraDrag => Vec::new(),
        Zone::CameraCount => vec![Item { action: Action::Idle, rect: whole, look: Look::CameraCount }],
        // All of it is what a laser drags (`vr.rs`): the press is not a button's.
        Zone::CameraLineUp => vec![Item { action: Action::Idle, rect: whole, look: Look::LineUp }],
        // Pointed through: VRChat's own laser and buttons stay as they are under it.
        Zone::CameraPattern => vec![Item { action: Action::Idle, rect: whole, look: Look::Pattern }],
        Zone::CameraShare | Zone::CameraShareDesk => facts.camera.share.as_ref().map_or_else(Vec::new, |s| share_sheet::share_items(w, h, s)),
        Zone::CameraChooser => facts.camera.share.as_ref().map_or_else(Vec::new, |s| share_sheet::chooser_items(w, h, s)),
        Zone::CameraWebBar => web_bar(w, h, facts),
        Zone::CameraWeb => {
            let state = facts.camera.web.as_ref().map(|web| &web.state);
            let mut items = vec![Item { action: if state == Some(&WebState::Shown) { Action::WebPage } else { Action::Idle }, rect: whole, look: Look::Web }];
            // Slow or failed: a way out on the page itself, beside the bar's Open in browser and close.
            if matches!(state, Some(WebState::Slow | WebState::Failed(_))) {
                let (bw, bh) = (200.0, 44.0);
                items.push(Item { action: Action::WebRetry, rect: r((w - bw) / 2.0, h / 2.0 + 112.0, bw, bh), look: Look::WebButton { icon: icons::ARROW_CLOCKWISE, label: tr("Try again") } });
            }
            items
        }
        Zone::WheelStop | Zone::QmStop if stop_shown(facts) => vec![Item { action: stop_action(facts), rect: whole, look: Look::Stop }],
        Zone::WheelStop | Zone::QmStop => Vec::new(),
        Zone::QmQuit if quit_shown(facts) && quit_expand::expanded(facts) && quit_expand::is_grown(size) => quit_expand::items(w, h, facts),
        Zone::QmQuit if quit_shown(facts) => vec![Item { action: Action::QuitAll, rect: whole, look: Look::QuitPill }],
        Zone::QmQuit => Vec::new(),
        // On a screen N4N0's mark keeps its place at the start of the row, and presses it too.
        Zone::QmUpdate if update_shown(facts) => vec![Item { action: Action::Update, rect: whole, look: Look::Update }],
        Zone::QmUpdate => Vec::new(),
        Zone::QmShare => facts.share_here.as_ref().filter(|_| !stop_shown(facts)).map_or_else(Vec::new, |t| share_here::items(w, h, t)),
        Zone::WheelVeil => vec![Item { action: Action::Idle, rect: whole, look: Look::Blank }],
        Zone::WheelMenu | Zone::QmBefore => before_draw::items(zone, w, h, facts),
        Zone::WheelHide => vec![Item { action: Action::Hide, rect: whole, look: Look::HideWord }],
        // The wing's tiles, each a part of its own.
        Zone::WingName => {
            // One close at a time: the sheet has its own.
            if facts.vr_close && facts.sheet.is_none() {
                // One pill, the mark at its start (a judge found the mark jammed against a Hide of its own). What runs is said in the
                // beta chip's row over it ([`draw_caption`]), never beside it: a 36-unit name pill under the mark cut its words (batch 1216 [11]).
                vec![Item { action: Action::Hide, rect: whole, look: Look::HideWord }]
            } else {
                Vec::new()
            }
        }
        Zone::WingWorlds => tile(Action::Worlds, icons::GLOBE_HEMISPHERE_WEST, tr("Worlds in 3D"), true),
        Zone::WingYouTube => tile(Action::Page(Target::YouTube), icons::YOUTUBE_LOGO, "YouTube", false),
        Zone::WingInstances => tile(Action::Page(Target::Instances), icons::CLOCK, tr("Instances"), false),
        Zone::WingPictures => tile(Action::Pictures, icons::IMAGES, tr(MEDIA), false),
        // In a headset, Fast walk (Enzo, 2026-12-01: "replace the 'Assistant' tile by a 'fast walk' tile"; Ask N4N0 stays on the head's tabs and in All tools).
        // On the desktop and in a Mac's headset, where Fast walk cannot work, Ask N4N0 as before.
        // (Before VRChat there is nobody to walk: [`before_draw::side`].)
        Zone::WingTalk if facts.before.is_some() => {
            let (action, icon, label) = before_draw::side(&facts.before.unwrap_or_default());
            tile(action, icon, label, false)
        }
        Zone::WingTalk if !facts.desktop && !facts.mac_headset => with_walk_back(tile(Action::FastWalk, icons::PERSON_SIMPLE_RUN, tr("Fast walk"), false), facts),
        Zone::WingTalk => with_assistant_switch(vec![Item { action: Action::Talk, rect: whole, look: Look::Talk }], facts),
        Zone::WingAll => tile(Action::All, icons::SQUARES_FOUR, tr_ctx("tile", "All tools"), false),
        Zone::WingPlaying => {
            let mut out = vec![Item { action: Action::PlayPause, rect: whole, look: Look::Playing }];
            // Its YouTube link, once known, one press from the clipboard (batch 1201 C: a browser's YouTube video showed no link here).
            if let Some(chip) = playing_link_chip(whole, facts) {
                out.push(Item { action: Action::PlayingLink(Target::CopyPlaying), rect: chip, look: Look::PlayingChip });
            }
            out
        }
        // Over Now playing (batch 1201 D): N4N0 and three people, More, "Ask N4N0 / Message friend" and its microphone.
        Zone::WingSocial => social_sheet::wing_items(whole.width(), whole.height(), facts).into_iter().map(|i| Item { rect: i.rect.translate(whole.min.to_vec2()), ..i }).collect(),
        Zone::QmStrip => strip(w, h, facts),
        Zone::SheetHint => Vec::new(),
        Zone::SheetPeek => vec![Item { action: Action::Peek, rect: whole, look: Look::PeekWord }],
        Zone::SheetCorner => corner_float_items(facts, w, h),
        Zone::SheetBack => {
            // In a headset the head's buttons are of the size of the sheet's own (round 14's judges: tabs much smaller than the buttons under them, for a laser).
            let head = head(facts, w);
            let mut out = vec![
                Item { action: Action::CloseSheet, rect: head.close, look: Look::Close },
                Item { action: Action::Back, rect: head.back, look: Look::HeadBack },
            ];
            // Before VRChat there is nothing under the page to reach.
            if facts.before.is_none() {
                out.push(Item { action: Action::Peek, rect: head.peek, look: Look::HeadPeek });
            }
            // All tools' corner (batch 1201 C), laid before the head's tabs go into the list.
            let corner = match facts.sheet {
                Some(Sheet::All) => corner_items(facts, &head),
                Some(Sheet::Arrange) => arrange_ways(facts, &head),
                _ => Vec::new(),
            };
            out.extend(head.tabs);
            // While a recording runs, its Stop on every sheet's head, laid with the rest of it by measure (Enzo, F13).
            if let Some(rect) = head.stop {
                out.push(Item { action: stop_action(facts), rect, look: Look::Stop });
            }
            // While a capture shows around the person: it is one press from gone, wherever on the sheet.
            if let Some(rect) = head.hide_view {
                out.push(Item { action: Action::HideView, rect, look: Look::HideView });
            }
            // All tools' corner (batch 1201 C): VRChat's servers and Orbiters' memory, at the head's end, before its round buttons.
            out.extend(corner);
            // On Worlds in 3D, the world's side panel has it.
            if let Some(rect) = head.small_view {
                out.push(Item { action: Action::SmallView(!facts.view_small), rect, look: Look::SmallView });
            }
            // What plays, where the head has room for it beside its tabs (All tools has it on its page).
            if let Some(at) = head.transport {
                let b = HEAD_TRANSPORT;
                out.push(Item { action: Action::Previous, rect: r(at, head.close.center().y - b / 2.0, b, b), look: Look::Transport(icons::SKIP_BACK) });
                out.push(Item { action: Action::PlayPause, rect: r(at + b + 4.0, head.close.center().y - b / 2.0, b, b), look: Look::Transport(transport_icon) });
                out.push(Item { action: Action::Next, rect: r(at + (b + 4.0) * 2.0, head.close.center().y - b / 2.0, b, b), look: Look::Transport(icons::SKIP_FORWARD) });
            }
            out
        }
        // The sheet's page, as its sheet says ([`sheet_items`]) or N4N0's own.
        Zone::Takeover => facts.sheet.map_or_else(Vec::new, |s| sheet_items(s, facts)),
    }
}

/// Whether Quit everything shows over the wing's caption ([`Zone::QmQuit`]): in a headset on Windows, the tiles not hidden.
pub fn quit_shown(facts: &Facts) -> bool {
    !facts.desktop && cfg!(windows) && !facts.hidden
}

/// The wing's name and what is said over it are a screen's ([`draw_caption`]), not a headset's.
pub(super) fn on_a_screen(facts: &Facts) -> bool {
    facts.desktop && !facts.vr_close
}

/// Whether the update button shows over the wing ([`Zone::QmUpdate`]): while there is an update to tell of, the tiles not hidden, and Quit
/// everything's grown card not lying there.
pub fn update_shown(facts: &Facts) -> bool {
    facts.update.is_some() && !facts.hidden && !(quit_shown(facts) && quit_expand::expanded(facts))
}

/// N4N0's mark beside the update button on a screen: where the button starts.
pub(super) const UPDATE_MARK: f32 = 38.0;

/// How much higher than any other's the button's own words may be: what happens to N4N0 is said whole, in every language and look.
const UPDATE_WORDS_MORE: f32 = 74.0;

/// How much of the wing's caption the update button's row takes at its foot, in the menu's units.
pub fn update_row(facts: &Facts) -> f32 {
    use crate::overlay::orbit::zones::{QM_QUIT, QM_UPDATE, QM_UPDATE_GAP};
    // In a headset it stands clear of Quit everything, which is a little taller than the beta's row.
    QM_UPDATE + QM_UPDATE_GAP + if on_a_screen(facts) { 0.0 } else { QM_UPDATE_GAP + (QM_QUIT - BETA_ROW) / 2.0 }
}

/// With the update button among the Quick Menu's `places`, the wing's caption has its row under its words: as much higher, its foot where
/// it was. On a screen never past the window's top (its words then give up lines, [`words_left_layout`]).
pub fn over_the_update(places: &mut [zones::Placed], facts: &Facts) {
    if !places.iter().any(|p| p.zone == Zone::QmUpdate) {
        return;
    }
    for p in places.iter_mut().filter(|p| p.zone == Zone::QmCaption) {
        let top = p.rect.top() - (update_row(facts) + UPDATE_WORDS_MORE) * p.unit;
        p.rect.min.y = if on_a_screen(facts) { top.max(p.rect.top().min(0.0)) } else { top };
    }
}

/// All tools' corner pills, laid from the head's end leftwards: Orbiters' memory last, VRChat's servers before it.
pub fn corner_items(facts: &Facts, head: &Head) -> Vec<Item> {
    // In a headset the status and usage pills float over the window ([`corner_place`]): the head keeps Quit everything as its power sign alone, and its room
    // for what is pointed at (batch 1205).
    if corner_floats(facts) {
        return corner_laid(facts, head, true);
    }
    // Round 8: VRChat's status, the usage pill and Quit everything all in the head when they fit; else Quit everything as its
    // power sign alone first (pointing at it says what it does), so that the status pill stays.
    let full = corner_laid(facts, head, false);
    if full.iter().any(|i| i.look == Look::ServicePill) {
        return full;
    }
    corner_laid(facts, head, true)
}

pub(super) fn corner_laid(facts: &Facts, head: &Head, compact_quit: bool) -> Vec<Item> {
    let font = head_pill_font(facts);
    let (top, high) = (head.close.top(), head.close.height());
    let mut end = head.end;
    let mut out = Vec::new();
    // Never over the page's name (its icon, its name in the language now, then air), whatever else the head holds now.
    // (The retro look draws it in capitals.)
    let name = if look::retro() { sheet_name(&facts.sheet_title).to_uppercase() } else { sheet_name(&facts.sheet_title).to_string() };
    let title_end = head.title_x + 28.0 + measure(&name, &head_title_font()) + 12.0;
    let mut lay = |action, look, wide: f32| {
        if end - wide < title_end {
            return false;
        }
        out.push(Item { action, rect: r(end - wide, top, wide, high), look });
        end -= wide + 6.0;
        true
    };
    // Quit everything (batch 1201 C) left All tools' head for the wing, over its caption (batch 1214 item 22: [`Zone::QmQuit`]).
    let _ = (compact_quit, &font, high);
    lay(Action::ArrangeTools, Look::HeadArrange, high);
    if !corner_floats(facts) {
        for (action, look, wide) in corner_pills(facts, (head.end - high - 6.0 - title_end).max(0.0)) {
            lay(action, look, wide);
        }
    }
    out
}

/// What an arrangement is left and changed by, at the head's end: Done last. Their words; where the page's name leaves no more, Undo's sign alone, then Customize's.
pub(super) fn arrange_ways(facts: &Facts, head: &Head) -> Vec<Item> {
    let font = head_pill_font(facts);
    let (top, high) = (head.close.top(), head.close.height());
    let start = head.title_x + 28.0 + measure(sheet_name(&facts.sheet_title), &head_title_font()) + 12.0;
    let wide = |does: ArrangeDo, named: bool| if named { (measure(does.words(), &font) + 26.0 + HEAD_PILL_PAD * 2.0).ceil() } else { high };
    let all = [ArrangeDo::Look, ArrangeDo::Undo, ArrangeDo::Done];
    let mut left = head.end - start - wide(ArrangeDo::Done, true) - 2.0 * high - 3.0 * 6.0;
    let named = [ArrangeDo::Look, ArrangeDo::Undo].map(|does| {
        let more = wide(does, true) - high;
        let fits = more <= left;
        left -= if fits { more } else { 0.0 };
        (does, fits)
    });
    let mut end = head.end;
    all.into_iter().rev().map(|does| {
        let named = named.iter().all(|n| n.0 != does || n.1);
        let w = wide(does, named);
        let rect = r(end - w, top, w, high);
        end -= w + 6.0;
        let action = if does == ArrangeDo::Undo && !facts.can_undo { Action::Idle } else { Action::Arranging(does) };
        Item { action, rect, look: Look::HeadDo { does, named } }
    }).collect()
}

impl ArrangeDo {
    pub fn words(self) -> &'static str {
        match self {
            Self::Look => tr("Customize"),
            Self::Undo => tr("Undo"),
            Self::Done => tr("Done"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Look => icons::PALETTE,
            Self::Undo => icons::ARROW_COUNTER_CLOCKWISE,
            Self::Done => icons::CHECK,
        }
    }
}

/// What the Free space chip shows when there is something to free (same formatted bytes as the sheet's footer).
pub fn free_space_chip_words(bytes: u64) -> Option<String> {
    (bytes > 0).then(|| crate::controller::vrchat_cache::bytes_said(bytes))
}

/// Floating pills above the page's top-right edge, laid right-to-left: Orbiters' usage when measured, VRChat's servers status,
/// and immediately left of status, Free space. When `max_width` is too tight for all chips with the Free space amount,
/// Free space drops its amount first and keeps its broom icon.
pub(super) fn corner_pills(facts: &Facts, max_width: f32) -> Vec<(Action, Look, f32)> {
    let font = head_pill_font(facts);
    let (_, h) = head_button(facts);
    let mut out = Vec::new();
    if facts.corner.cpu_percent.is_some() {
        // As wide as two-digit figures, whatever they are now: the head does not move as they change.
        let steady = usage_words(88.0, facts.corner.gpu_percent.map(|_| 88.0));
        out.push((Action::Footprint, Look::MemoryPill, (measure(&steady, &font) + 22.0 + HEAD_PILL_PAD * 2.0).ceil()));
    }
    out.push((Action::ServiceStatus, Look::ServicePill, (measure(facts.corner.service.says(), &font) + 22.0 + HEAD_PILL_PAD * 2.0).ceil()));
    if crate::controller::vrchat_cache::HERE {
        let used: f32 = out.iter().map(|p| p.2).sum::<f32>() + CORNER_GAP * out.len() as f32;
        let full = free_space_chip_words(facts.free_space_bytes)
            .map(|w| (measure(&w, &font) + 22.0 + HEAD_PILL_PAD * 2.0).ceil());
        let (compact, wide) = match full {
            Some(w) if used + w <= max_width + 0.5 => (false, w),
            _ => (true, h),
        };
        out.push((Action::FreeSpace, Look::FreeSpacePill { compact }, wide));
    }
    // Left of Free space (Enzo's place for it, batch 1214 img 02): round at rest, as wide as its time while a video records.
    if let Some(pill) = facts.corner.record {
        let wide = if pill.recording { (measure(&clock(88 * 60 + 88), &font) + 22.0 + HEAD_PILL_PAD * 2.0).ceil() } else { h };
        let used: f32 = out.iter().map(|p| p.2).sum::<f32>() + CORNER_GAP * out.len() as f32;
        // (And the bug's, which is always there.)
        if used + wide + CORNER_GAP + h <= max_width + 0.5 {
            out.push((Action::RecordView, Look::RecordPill, wide));
            if pill.mic.is_some() && used + wide + (CORNER_GAP + h) * 2.0 <= max_width + 0.5 {
                out.push((Action::VideoMic, Look::VideoMic, h));
            }
        }
    }
    // The bug, leftmost and always there: a page whose bug is gone is the one that cannot be told of.
    out.push((Action::Problem, Look::ProblemPill, h));
    out
}

/// Whether the status and usage pills float over the page's top edge ([`Zone::SheetCorner`]) rather than lie in its head: on every page, on a screen and in a
/// headset. In a headset the head says what the laser points at, and the pills hid it (Enzo, batch 1205); then he wanted them on every page, and on the desktop
/// too, where they were in All tools' head only (batch 1206: "it would be nice to be able to see it in all the other menus").
pub fn corner_floats(facts: &Facts) -> bool {
    facts.sheet.is_some()
}


/// How far over the window's top edge the floating pills lie, in its head's units.
pub const CORNER_LIFT: f32 = 10.0;
pub(super) const CORNER_GAP: f32 = 6.0;

/// Where the floating pills lie above a sheet's head `head_width` wide, in its units from its top left: their row ends where the head's close does,
/// [`CORNER_LIFT`] over its top edge, as high as its buttons. None where they do not float ([`corner_floats`]).
pub fn corner_place(facts: &Facts, head_width: f32) -> Option<Rect> {
    if !corner_floats(facts) {
        return None;
    }
    let close = head(facts, head_width).close;
    let pills = corner_pills(facts, close.right());
    let wide = pills.iter().map(|p| p.2).sum::<f32>() + CORNER_GAP * (pills.len().max(1) - 1) as f32;
    Some(Rect::from_min_max(pos2(close.right() - wide, -CORNER_LIFT - close.height()), pos2(close.right(), -CORNER_LIFT)))
}

/// The floating pills on their part `w` x `h`, laid from its right end: what Orbiters uses rightmost, VRChat's servers before it, and Free space immediately left of servers.
pub fn corner_float_items(facts: &Facts, w: f32, h: f32) -> Vec<Item> {
    let mut end = w;
    let mut out = Vec::new();
    for (action, look, wide) in corner_pills(facts, w) {
        out.push(Item { action, rect: r(end - wide, 0.0, wide, h), look });
        end -= wide + CORNER_GAP;
    }
    out
}

/// Where what the head says (a status, what is pointed at) must end on All tools: before what its corner keeps in the head.
pub(super) fn said_end(facts: &Facts, head: &Head) -> f32 {
    let kept = match facts.sheet {
        Some(Sheet::All) => corner_items(facts, head),
        Some(Sheet::Arrange) => arrange_ways(facts, head),
        _ => return head.end,
    };
    kept.iter().map(|i| i.rect.left() - 10.0).fold(head.end, f32::min)
}

/// What the usage pill says: Orbiters' processor share, and its graphics card's when it is known (else the processor alone).
pub fn usage_words(cpu: f32, gpu: Option<f32>) -> String {
    let cpu = format!("{:.0}", cpu.max(0.0));
    match gpu {
        Some(gpu) => tr!("CPU {cpu} % · GPU {gpu} %", cpu = cpu, gpu = format!("{:.0}", gpu.max(0.0))),
        None => tr!("CPU {cpu} %", cpu = cpu),
    }
}

/// Where the wing's Now playing has the YouTube link of what plays (a round chip at its right end, a laser's size), when one is known.
pub fn playing_link_chip(tile: Rect, facts: &Facts) -> Option<Rect> {
    if facts.music.is_none() || !facts.can_copy_playing {
        return None;
    }
    let side = (tile.height() - 18.0).clamp(26.0, 40.0);
    Some(Rect::from_center_size(pos2(tile.right() - 7.0 - side / 2.0, tile.center().y), Vec2::splat(side)))
}

/// All tools' accessories, and only what can work here. Social is not among them: it is the live tile beside them ([`social_sheet::tile_items`]).
/// Enzo, 2026-12-02, crossed out of the grid: Ask N4N0 (the head's Ask tab on every other page, Social's N4N0 conversation and the quick
/// menu's row), Call (N4N0's own menu, and asking N4N0), VRChat cache (Home's card, which SteamVR's dashboard shows), FPS booster
/// (Settings here, as in the window, and asking N4N0) and Open Orbiters (the tray; SteamVR's dashboard is Home). Enzo, 2026-12-08: Mirror
/// ("I don't see what it does and nothing happens when you click on it. You can remove it"); N4N0's own menu on the avatar keeps its mirror page.
pub(in crate::overlay::orbit) fn accessories(facts: &Facts) -> Vec<(Action, &'static str, &'static str)> {
    let mut small: Vec<(Action, &'static str, &'static str)> = Vec::new();
    if facts.can_states {
        small.push((Action::Page(Target::States), icons::BOOKMARKS_SIMPLE, tr("Avatar state")));
    }
    if facts.can_light {
        small.push((Action::Page(Target::Light), icons::LIGHTBULB, tr_ctx("lamp", "Light")));
    }
    if !facts.desktop {
        if !facts.mac_headset {
            small.push((Action::FastWalk, icons::PERSON_SIMPLE_RUN, tr("Fast walk")));
        }
        small.push((Action::Page(Target::Tracking), icons::VIRTUAL_REALITY, tr(crate::vr_space::TITLE)));
    }
    small.push((Action::Page(Target::WorldFeedback), icons::HEART, tr("World feedback")));
    // No QR code here (REQUEST15 item 2): reading one needs VRChat's camera open already, so it is a tile beside the camera, and only there.
    small.push((Action::Page(Target::Suggest), icons::CHAT_TEARDROP_TEXT, tr("Suggest")));
    // Public avatars to wear (batch 1201 E).
    small.push((Action::PublicAvatars, icons::PERSON_ARMS_SPREAD, tr(crate::public_avatars::TITLE)));
    // What the headset shows, or VRChat's window on the desktop (REQUEST15 item 2), is read on this computer.
    if orbiters_core::here::HERE.reads() && !facts.mac_headset {
        small.push((Action::Translate, icons::GLOBE, tr("Translation")));
    }
    // Only while the worn avatar has the gun: no page that could do nothing.
    if facts.can_avatar_gun && orbiters_core::osc::VRCHAT_RUNS_HERE {
        small.push((Action::AvatarGun, icons::CROSSHAIR, tr(avatar_gun_sheet::TITLE)));
    }
    small.push((Action::Settings, icons::GEAR_SIX, tr("Settings")));
    // Quit everything is in the head's corner (`corner_items`): the accessories keep their room.
    if let Some(shown) = facts.before {
        // The VR settings are in the row under the page, on every page: not here a second time (batch 1295).
        small.retain(|(action, ..)| !crate::overlay::orbit::before::needs_vrchat(*action) && !(shown.row && *action == Action::Page(Target::Tracking)));
        // What one comes for with the avatar worn and no game: the first of them (batch 1291). (Round the wheel, where there is no row.)
        if let Some(at) = small.iter().position(|(action, ..)| *action == Action::Page(Target::Tracking)) {
            small[..=at].rotate_right(1);
        }
    }
    small
}

/// The wing's name has something running to say: a recording's clock or a capture's progress.
/// What runs, said in the beta chip's row over the wing in a headset: a recording's clock, or a 3D picture's progress.
pub(super) fn running_chip(facts: &Facts) -> Option<(String, Color32)> {
    if facts.recording {
        Some((clock(facts.recording_seconds.unwrap_or(0)), theme::REC))
    } else {
        facts.reconstructing.map(|done| (format!("3D {:.0}%", done * 100.0), look::accent()))
    }
}

/// A tab with its icon alone, in a headset: as wide as a laser needs.
pub(super) const COMPACT_TAB_VR: f32 = 46.0;

/// Where every sheet has its Back.
pub(super) const BACK_AT: f32 = 8.0;

/// Where the head's round buttons are, and how large: a laser's size in a headset, the size of the sheet's own buttons.
pub(super) fn head_button(facts: &Facts) -> (f32, f32) {
    // In a headset everything in the head is 36 high: Back, the tabs, Hide 3D and the close (round 19's judges).
    if facts.desktop { (7.0, 30.0) } else { (4.0, 36.0) }
}

/// What Stop does now: nothing once it was pressed and the recording is being saved.
pub(super) fn stop_action(facts: &Facts) -> Action {
    if facts.rec_stopping { Action::Idle } else { Action::StopRecording }
}

/// What the camera's Record does now: start, stop, or nothing while another capture is under way or this one stops.
pub(super) fn camera_record_action(facts: &Facts) -> Action {
    if facts.rec_stopping {
        Action::Idle
    } else if facts.recording || facts.rec_starting {
        Action::StopRecording
    } else if facts.capture_busy {
        Action::Idle
    } else {
        Action::Record
    }
}

/// The bar over the camera's page: its name, Open in browser, and its close, each a laser's size.
pub(super) fn web_bar(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    if facts.camera.web.is_none() {
        return Vec::new();
    }
    let b = h - 4.0;
    let open = 218.0;
    vec![
        Item { action: Action::Idle, rect: r(0.0, 2.0, w - b - open - 12.0, b), look: Look::WebTitle },
        Item { action: Action::WebOpen, rect: r(w - b - open - 6.0, 2.0, open, b), look: Look::WebButton { icon: icons::ARROW_SQUARE_OUT, label: tr("Open in browser") } },
        Item { action: Action::WebClose, rect: r(w - b, 2.0, b, b), look: Look::Close },
    ]
}

/// What a Stop pill `high` units tall needs across to say its clock (or Starting, Stopping, whichever is longest: it does not change size as they change) and, when
/// `worded`, its Stop: measured in the language now ([`stop_parts`]).
pub fn stop_width(high: f32, worded: bool) -> f32 {
    let (square, small, big) = stop_parts(high);
    let said = [clock(0), clock(3599), tr("Starting…").to_string(), tr("Stopping…").to_string()].iter().map(|w| measure(w, &small)).fold(0.0, f32::max);
    let lead = high * 0.5 + square / 2.0 + 8.0;
    if worded {
        (lead + said + 14.0 + measure(tr_ctx("stop recording", "Stop"), &big) + high * 0.42).ceil()
    } else {
        // Beside Hide 3D and Small here in a headset's head there is room for no words: a round red button with its square, as wide as the close.
        high
    }
}

/// A Stop pill's square, and its words' fonts: its clock, and the word Stop.
pub(super) fn stop_parts(high: f32) -> (f32, FontId, FontId) {
    let size = (high * 0.4).clamp(12.0, 16.0);
    ((high * 0.36).clamp(10.0, 15.0), look::font(size - 1.0, weight::SEMIBOLD), look::font(size, weight::BOLD))
}

/// The least a pill of the sheet's head is across, and what it holds on each side of its words.
pub(super) const HEAD_PILL_LEAST: f32 = 72.0;
pub(super) const HEAD_PILL_PAD: f32 = 14.0;
/// What plays's three buttons in the head, and how far apart the head's round buttons stand: a laser on one is not on the other.
pub(super) const HEAD_TRANSPORT: f32 = 26.0;
pub(super) fn head_gap(facts: &Facts) -> f32 {
    if facts.desktop { 6.0 } else { 10.0 }
}

/// Text measured with the fonts it is drawn with, in the language now: what a control needs to say it whole. Enzo, 2026-11-11 (IMG1): French ran out of the head's pills
/// and over the title, which were laid out for English, by a count of letters.
pub fn measure(text: &str, font: &FontId) -> f32 {
    with_measuring_fonts(|ctx, cache| {
        let font_key = (font.size.to_bits(), font.family.clone());
        if let Some(&w) = cache.borrow().get(&font_key).and_then(|m| m.get(text)) {
            return w;
        }
        let w = Painter::new(ctx.clone(), egui::LayerId::background(), Rect::EVERYTHING)
            .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x;
        let mut map = cache.borrow_mut();
        let entries = map.entry(font_key).or_default();
        if entries.len() < 256 {
            entries.insert(text.to_owned(), w);
        }
        w
    })
}

/// How tall `text` is wrapped at `width`, with the fonts it is drawn with (`Painter::layout`, as it is drawn): what a row must make room for
/// before it is painted, where a translation needs a line more than English (second Mac pass, 2026-12-21: pt-BR's Rendering line).
pub fn measure_wrapped(text: &str, font: &FontId, width: f32) -> f32 {
    with_measuring_fonts(|ctx, _| Painter::new(ctx.clone(), egui::LayerId::background(), Rect::EVERYTHING).layout(text.to_string(), font.clone(), Color32::WHITE, width).size().y)
}

type MeasureCache = std::cell::RefCell<std::collections::HashMap<(u32, egui::FontFamily), std::collections::HashMap<String, f32>>>;

/// The fonts that [`measure`] and [`measure_wrapped`] lay text out with, in the language now, and the widths already measured.
fn with_measuring_fonts<R>(f: impl FnOnce(&egui::Context, &MeasureCache) -> R) -> R {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    thread_local! {
        static FONTS: (egui::Context, Cell<Option<(orbiters_i18n::Language, u64)>>, MeasureCache) = {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            (ctx, Cell::new(None), RefCell::new(HashMap::new()))
        };
    }
    FONTS.with(|(ctx, seen, cache)| {
        // Fonts are there after a first frame, and a language's own (Japanese's) after one in it.
        let now = (orbiters_i18n::language(), orbiters_ui::faces::mark());
        if seen.get() != Some(now) {
            orbiters_ui::follow(ctx);
            // Nothing is painted from it: its fonts' atlas is let go.
            ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
            seen.set(Some(now));
            cache.borrow_mut().clear();
        }
        f(ctx, cache)
    })
}

/// The words of a pill in the head, and its font.
pub(super) fn head_pill_font(facts: &Facts) -> FontId {
    look::font(if facts.desktop { 13.0 } else { 13.5 }, weight::SEMIBOLD)
}

/// How wide a pill of the head is that says the longest of `labels`: whichever it says, it does not change size under the laser.
pub(super) fn head_pill_width(facts: &Facts, labels: &[&str]) -> f32 {
    let font = head_pill_font(facts);
    let words = labels.iter().map(|l| measure(l, &font)).fold(0.0, f32::max);
    (words + HEAD_PILL_PAD * 2.0).max(HEAD_PILL_LEAST).ceil()
}

/// What the head's title says, and its font, where no tab is the page's.
pub(super) fn head_title_font() -> FontId {
    look::font(18.0, weight::SEMIBOLD)
}

/// Where everything in a sheet's head lies, each as wide as what it says measures in the language now: Back, the tools as tabs (named where they all fit, else icons with the
/// open one named), or the page's own name; at the right end its close, the way to VRChat's own menus beside it, and while a capture shows its Hide 3D and its Small
/// here. Nothing is laid by a count of letters.
pub struct Head {
    pub back: Rect,
    pub close: Rect,
    pub peek: Rect,
    pub hide_view: Option<Rect>,
    pub small_view: Option<Rect>,
    /// A recording's Stop, while one runs (Enzo, F13): left of Hide 3D and Small here, before the tabs, which make room for it.
    pub stop: Option<Rect>,
    /// Where what plays's three buttons start, when the head shows them.
    pub transport: Option<f32>,
    pub tabs: Vec<Item>,
    /// Where the page's name starts (its mark first), when no tab is the page's, and where whatever is said in the head must end.
    pub title_x: f32,
    pub end: f32,
}

/// Measured size of the "Show Orbiters" pill in Quick Menu units for the active language and surface.
pub fn show_pill_size(facts: &Facts) -> Vec2 {
    let (_, h) = head_button(facts);
    let font = head_pill_font(facts);
    let wide = (measure(tr("Show Orbiters"), &font) + h * 0.9 + HEAD_PILL_PAD + 2.0).ceil().max(h * 3.5);
    vec2(wide, h)
}

/// The way to VRChat's own menus: its pill rect in Quick Menu units (above the top-right of VRChat's Quick Menu group,
/// clear of the Quick Menu, its header, and both wings).
pub fn peek_place(facts: &Facts, _head_width: f32) -> Rect {
    let size = show_pill_size(facts);
    zones::show_pill_units(size.x, size.y)
}

/// The tools named on the tabs, and which is open.
/// The page of pictures, 3D pictures and recordings, its tile and its tab (batch 1213: was "Pictures"; the owner's "Medias").
pub const MEDIA: &str = mark("Media");

pub(super) const HEAD_TOOLS: [(Action, &str, &str); 6] = [
    (Action::Worlds, icons::GLOBE_HEMISPHERE_WEST, mark("Worlds")),
    (Action::Page(Target::YouTube), icons::YOUTUBE_LOGO, "YouTube"),
    (Action::Page(Target::Instances), icons::CLOCK, mark("Instances")),
    (Action::Pictures, icons::IMAGES, MEDIA),
    (Action::Social, icons::USERS, mark("Socials")),
    (Action::All, icons::SQUARES_FOUR, mark("All tools")),
];

/// Whether the page up is this tool's own, whatever it shows of it now (a world's page is still Worlds in 3D, a picture shown large still Pictures): what its tile or
/// its tab pressed again closes.
pub fn tool_is_open(facts: &Facts, action: Action) -> bool {
    match (facts.sheet, action) {
        (Some(Sheet::Worlds), Action::Worlds)
        | (Some(Sheet::All), Action::All)
        | (Some(Sheet::Pictures), Action::Pictures)
        | (Some(Sheet::Social), Action::Social) => true,
        // Ask N4N0 is N4N0's conversation in Social since batch 1202 (reached from the Quick Menu wing and inside Socials).
        (Some(Sheet::Social), Action::Talk) => facts.social.open == SocialKey::N4n0,
        (Some(Sheet::Instances), Action::Page(Target::Instances)) | (Some(Sheet::Results | Sheet::VideoHistory), Action::Page(Target::YouTube)) => true,
        (Some(Sheet::Menu), Action::Page(Target::YouTube)) => facts.sheet_title == "YouTube",
        _ => false,
    }
}

pub fn head(facts: &Facts, w: f32) -> Head {
    let (top, b) = head_button(facts);
    let gap = head_gap(facts);
    let back = r(BACK_AT, top, b, b);
    let close = r(w - 10.0 - b, top, b, b);
    let peek = r(close.left() - gap - b, top, b, b);
    let mut end = peek.left() - hide_view_gap(facts);
    let (mut hide_view, mut small_view) = (None, None);
    if facts.view_showing {
        let wide = head_pill_width(facts, &[tr("Hide 3D")]);
        let rect = r(end - wide, top, wide, b);
        end = rect.left() - 6.0;
        hide_view = Some(rect);
        if facts.sheet != Some(Sheet::Worlds) {
            let wide = head_pill_width(facts, &[tr("Around you"), tr_ctx("view", "Small")]);
            let rect = r(end - wide, top, wide, b);
            end = rect.left() - 6.0;
            small_view = Some(rect);
        }
    }
    // A recording's Stop, as wide as what it says measures in the language now; with Hide 3D and Small here beside it, a round button with its square.
    let stop = stop_shown(facts).then(|| {
        let wide = stop_width(b, !facts.view_showing);
        let rect = r(end - wide, top, wide, b);
        end = rect.left() - 6.0;
        rect
    });
    end -= 6.0;
    let start = back.right() + 6.0;
    // All tools has the tools as large tiles right under its head: its name after the Back.
    if matches!(facts.sheet, Some(Sheet::All | Sheet::Arrange)) {
        return Head { back, close, peek, hide_view, small_view, stop, transport: None, tabs: Vec::new(), title_x: back.right() + 8.0, end };
    }
    // ONE row of tabs on every page (Enzo, 2026-11-13: "the page tabs at the top doesn't look the same depending on which page we are on (e.g. youtube vs settings),
    // unify them"). Until then a page's name, what plays, a status or the pointer each chose between names with icons, names alone and icons alone. Now the row is
    // laid from the language and the head's width only ([`tab_row`]): the same tabs at the same places on every page, the open one lit. A page that is none of the six
    // tools (Settings, Smooth tracking, Microphones, FPS booster, a page of N4N0's menu) is one of All tools' and lights All tools.
    // While the head also holds a running thing's controls or words (a capture showing, a recording, a status), every tab is its icon, the open one lit, and the page's
    // name follows them: the same on every page. The row's room is the head's without any of those, so that it is the same whatever else the head holds.
    let row_end = peek.left() - head_gap(facts);
    let tabs = tab_row(facts, start, row_end, head_condensed(facts));
    let title_x = tabs.last().map_or(start, |t| t.rect.right() + 6.0);
    Head { back, close, peek, hide_view, small_view, stop, transport: None, tabs, title_x, end }
}

/// Whether the head holds more than its tabs, Back, its close and the way to VRChat's menus: what is running, the same on every page.
pub fn head_condensed(facts: &Facts) -> bool {
    facts.view_showing || stop_shown(facts) || status_now(facts).is_some()
}

/// The tab that is lit: the open tool's, and All tools' for a page reached from it.
/// Free space is opened from its floating chip above the page, so no head tab is lit while it is open.
pub fn tab_lit(facts: &Facts, action: Action) -> bool {
    if tool_is_open(facts, action) {
        return true;
    }
    // (Home is no tool: All tools is one of what it leads to.)
    if matches!(facts.sheet, Some(Sheet::FreeSpace | Sheet::Problem | Sheet::Launcher | Sheet::Arrange)) {
        return false;
    }
    let a_tools_page = facts.sheet.is_some() && !HEAD_TOOLS.iter().any(|t| tool_is_open(facts, t.0));
    a_tools_page && action == Action::All
}

/// A head tab's icon, where its name starts and what is left after its name; and the gap between two tabs.
pub(super) const TAB_LEAD: f32 = 25.0;
pub(super) const TAB_TRAIL: f32 = 9.0;
pub(super) const TAB_GAP: f32 = 3.0;
/// The size of a tab's name: this, or as much smaller as the language's six names need to lie whole in the head, never under the least.
pub(super) const TAB_FONT: f32 = 13.5;
pub(super) const TAB_FONT_LEAST: f32 = 11.5;
/// A head tab as its icon alone, in a headset.
pub(super) const ICON_TAB_VR: f32 = 40.0;

/// A tab's name, at `size`, lit or not; its width is always measured lit, so that it does not change as the page does.
pub fn head_tab_font(size: f32, on: bool) -> FontId {
    look::font(size, if on { weight::BOLD } else { weight::MEDIUM })
}

/// A tab with its name at `size`: whole units, so a row of them is a little longer than its names.
fn named_tab_width(facts: &Facts, label: &str, size: f32) -> f32 {
    let compact_w = if facts.desktop { 36.0 } else { COMPACT_TAB_VR };
    (TAB_LEAD + measure(label, &head_tab_font(size, true)) + TAB_TRAIL).ceil().max(compact_w)
}

/// The size of the tabs' names in the language now, for a row from `start` to `end`: one size for all six, whatever the page. The largest
/// whose tabs, as wide as they are drawn, lie whole in the row (Russian's names fitted by two units less than its tabs, and gave way to icons).
pub(super) fn tab_font_size(facts: &Facts, start: f32, end: f32) -> f32 {
    let row = |size: f32| HEAD_TOOLS.iter().map(|t| named_tab_width(facts, tr_ctx("tile", t.2), size) + TAB_GAP).sum::<f32>() - TAB_GAP;
    [TAB_FONT, 13.0, 12.0].into_iter().find(|size| start + row(*size) <= end).unwrap_or(TAB_FONT_LEAST)
}

/// The six tools along a sheet's head, from `start`: each its icon and its name, as wide as its name lit measures, or (`icons`) each its icon alone at one width.
pub fn tab_row(facts: &Facts, start: f32, end: f32, icons: bool) -> Vec<Item> {
    let (top, tall) = if facts.desktop { (7.0, 30.0) } else { (4.0, 36.0) };
    // As icons, a little narrower in a headset, still wider than a laser's dot: beside Hide 3D, Small here and a recording's Stop in the longest languages.
    let (icon_w, gap) = if facts.desktop { (36.0, TAB_GAP) } else { (ICON_TAB_VR, 2.0) };
    let size = tab_font_size(facts, start, end);
    let mut x = start;
    let mut tabs = Vec::with_capacity(HEAD_TOOLS.len());
    for (action, icon, label) in HEAD_TOOLS {
        let label = tr_ctx("tile", label);
        let width = if icons { icon_w } else { named_tab_width(facts, label, size) };
        tabs.push(Item { action, rect: r(x, top, width, tall), look: Look::HeadTab { icon, label, on: tab_lit(facts, action), named: !icons, size } });
        x += width + if icons { gap } else { TAB_GAP };
    }
    // Never a name cut short: a language whose names do not fit even at the least size has its icons.
    if !icons && x - TAB_GAP > end {
        return tab_row(facts, start, end, true);
    }
    tabs
}

/// The wing's tiles in a row: its mark, then the six.
pub(super) fn strip(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    const PAD: f32 = 5.0;
    // The mark, and the beta's chip under it.
    const MARK: f32 = 44.0;
    // What plays at its end, when anything does: the wing has it at its foot. And in a headset a way to put it away, as the wing has at its head. With a page up the
    // strip stays (OWNER DECISION, Enzo repeatedly, latest 2026-11-13; AGENTS.md, "Owner decisions"); only its Hide goes, the page's head having its own close.
    let hide = facts.vr_close && facts.sheet.is_none();
    let hide_wide = if hide { HIDE_TILES + GAP } else { 0.0 };
    let cells: f32 = if facts.music.is_some() { 7.7 } else { 6.0 };
    let width = (w - MARK - PAD * 2.0 - hide_wide - GAP * (cells.ceil() - 1.0)) / cells;
    let at = |c: f32| r(MARK + PAD + c * (width + GAP), PAD, width, h - PAD * 2.0);
    let tile = |action, icon, label, badge, rect| Item { action, rect, look: Look::Tile { icon, label, badge } };
    let mut items = vec![
        tile(Action::Worlds, icons::GLOBE_HEMISPHERE_WEST, tr("Worlds in 3D"), true, at(0.0)),
        tile(Action::Page(Target::YouTube), icons::YOUTUBE_LOGO, "YouTube", false, at(1.0)),
        tile(Action::Page(Target::Instances), icons::CLOCK, tr("Instances"), false, at(2.0)),
        tile(Action::Pictures, icons::IMAGES, tr(MEDIA), false, at(3.0)),
        // The wing's fifth tile: Fast walk in a headset, Ask N4N0 on the desktop ([`items`], `Zone::WingTalk`).
        if facts.desktop { Item { action: Action::Talk, rect: at(4.0), look: Look::Talk } } else if let Some((action, icon, label)) = facts.before.as_ref().map(before_draw::side) { tile(action, icon, label, false, at(4.0)) } else if facts.mac_headset { Item { action: Action::Talk, rect: at(4.0), look: Look::Talk } } else { tile(Action::FastWalk, icons::PERSON_SIMPLE_RUN, tr("Fast walk"), false, at(4.0)) },
        tile(Action::All, icons::SQUARES_FOUR, tr_ctx("tile", "All tools"), false, at(5.0)),
    ];
    if facts.music.is_some() {
        items.push(Item { action: Action::PlayPause, rect: r(at(6.0).left(), PAD, width * 1.7, h - PAD * 2.0), look: Look::PlayingSmall });
    }
    // Under the mark, where the beta's chip is; the mark presses it too.
    if facts.update.is_some() {
        items.push(Item { action: Action::Update, rect: r(2.0, PAD, MARK - 2.0, h - PAD * 2.0), look: Look::Update });
    }
    if hide {
        items.push(Item { action: Action::Hide, rect: r(w - PAD - HIDE_TILES, PAD, HIDE_TILES, h - PAD * 2.0), look: Look::HideWord });
    }
    with_walk_back(with_assistant_switch(items, facts), facts)
}

/// Fast walk's tiles with the way back to one's place at their end, while it is off and left the person away from it: on a tile about as tall as wide its
/// top right corner, on a wide low one its right end. A band round it takes presses and does nothing, as round the assistant's switch.
pub(super) fn with_walk_back(mut items: Vec<Item>, facts: &Facts) -> Vec<Item> {
    if facts.walk_left.is_none() || facts.fast_walk {
        return items;
    }
    let tiles: Vec<Rect> = items.iter().filter(|i| i.action == Action::FastWalk).map(|i| i.rect).collect();
    for tile in tiles {
        let side = walk_back_side(tile);
        let low = tile.width() >= tile.height() * 2.5;
        let center = if low { pos2(tile.right() - 8.0 - side / 2.0, tile.center().y) } else { pos2(tile.right() - side / 2.0, tile.top() + side / 2.0) };
        let chip = Rect::from_center_size(center, Vec2::splat(side));
        items.push(Item { action: Action::Idle, rect: chip.expand(assistant_guard(chip)).intersect(tile), look: Look::Blank });
        items.push(Item { action: space_sheet::pick(SpacePick::Ask(crate::vr_space::Ask::WalkBack)), rect: chip, look: Look::WalkBack });
    }
    items
}

fn walk_back_side(tile: Rect) -> f32 {
    (tile.width().min(tile.height()) * 0.44).clamp(30.0, 48.0).round()
}

/// The middle of the icon (`size` across) of `action`'s tile: the tile's own, but for Fast walk's beside its way back, which would lie over the figure on the
/// strip's narrow tile.
pub(super) fn tile_icon_x(tile: Rect, size: f32, action: Action, facts: &Facts) -> f32 {
    if action == Action::FastWalk && facts.walk_left.is_some() && !facts.fast_walk {
        // The button is drawn 2 inside its place.
        tile.center().x.min(tile.right() - walk_back_side(tile) + 2.0 - size / 2.0)
    } else {
        tile.center().x
    }
}

/// Where the assistant's switch is on a tile of Ask N4N0. On a tile about as tall as wide (the wing's, the strip's): its top right
/// corner, flush with the tile's edges (the corner is the easiest place to hit), about two fifths of its smaller side wide. On a wide
/// low one (All tools' accessories): its right end, its whole height, as a switch at the end of a row of Settings. Never under 30 units
/// wide nor 19 high: a laser's or a fingertip's size in a headset.
pub fn assistant_switch_rect(tile: Rect) -> Rect {
    if tile.width() >= tile.height() * 2.5 {
        let wide = tile.height().clamp(36.0, 64.0).round();
        return Rect::from_min_max(pos2(tile.right() - wide, tile.top()), tile.max);
    }
    let wide = (tile.width().min(tile.height()) * 0.44).clamp(30.0, 56.0).round();
    let high = (wide * 0.62).round();
    Rect::from_min_size(pos2(tile.right() - wide, tile.top()), vec2(wide, high))
}

/// How far round the switch a press does nothing: a laser or a finger that misses the switch by a little neither switches
/// the assistant nor opens its page (Enzo, 2026-11-16, of neighbouring controls pressed by mistake).
pub fn assistant_guard(switch: Rect) -> f32 {
    (switch.width().min(switch.height()) * 0.3).round().max(5.0)
}

/// The assistant's switch in its place (`place`, what a press takes, larger than what is drawn; `tile`, Ask N4N0's tile): a chip with the power sign,
/// the "3D" badge's sibling on Worlds in 3D (its size, its ring of the tile's colour, the product's green when on), chosen over a small knob switch and a
/// tab cut from the corner (2026-11-16, renders in `asktoggle/shots2/`: the knob read as a dark smudge at a headset's size, the tab broke the tile's
/// rounded outline). On a tile's corner: inside its rounded corner, never over its icon, which stays where its neighbours' are. At a row's end (All tools):
/// in its middle, as a row of Settings has its switch. Off: outlined in grey on a darker chip.
pub(super) fn assistant_mark(p: &Painter, place: Rect, tile: Rect, on: bool, hovered: bool, pressed: bool) {
    let corner = place.height() < 26.0;
    let pill = if corner {
        let inset = (place.height() * 0.2).clamp(2.0, 5.0).round();
        // Clear of the icon in the tile's middle (its glyph about 0.6 of its size wide), as `Look::Talk` places it.
        let icon = (tile.height() * 0.42).clamp(18.0, 32.0);
        let room = place.right() - inset - (tile.center().x + icon * 0.3 + 2.0);
        let wide = (place.height() * 0.68 * 1.6).min(room).max(14.0).round();
        let high = (wide / 1.6).round();
        Rect::from_min_size(pos2(place.right() - inset - wide, place.top() + inset), vec2(wide, high))
    } else {
        let high = (place.height() * 0.42).clamp(14.0, 20.0).round();
        Rect::from_min_size(pos2(place.right() - 10.0 - high * 1.6, place.center().y - high / 2.0), vec2(high * 1.6, high))
    };
    let radius = look::radius(pill.height() / 2.0);
    // Ringed in the tile's colour, as the badges are, so that it sits on the tile; white under a pointer.
    p.tile_filled(pill.expand(1.5), look::radius(pill.height() / 2.0 + 1.5), if hovered || pressed { Color32::WHITE } else { look::tile() });
    if on {
        p.tile_filled(pill, radius, look::accent());
    } else {
        p.tile_filled(pill, radius, theme::mix(look::tile(), Color32::BLACK, 0.45));
        p.tile_stroke(pill, radius, Stroke::new(1.2, theme::fg_4()), egui::StrokeKind::Inside);
    }
    widgets::icon(p, pill.center(), icons::POWER, pill.height() * 0.78, if on { look::on_accent() } else { theme::fg_4() });
}

/// Ask N4N0's tiles with the assistant's switch on their corner, while N4N0 is on: the one part laid over another (the last
/// part under a pointer is the one pressed, [`hit`]), with a band round it on the tile's side that takes presses and does
/// nothing.
pub(super) fn with_assistant_switch(mut items: Vec<Item>, facts: &Facts) -> Vec<Item> {
    if !facts.n4n0 {
        return items;
    }
    let tiles: Vec<Rect> = items.iter().filter(|i| i.action == Action::Talk && matches!(i.look, Look::Talk | Look::Small { .. })).map(|i| i.rect).collect();
    for tile in tiles {
        let switch = assistant_switch_rect(tile);
        let g = assistant_guard(switch);
        let guard = Rect::from_min_max(pos2(switch.left() - g, switch.top()), pos2(switch.right(), switch.bottom() + g)).intersect(tile);
        items.push(Item { action: Action::Idle, rect: guard, look: Look::Blank });
        items.push(Item { action: Action::AssistantSwitch, rect: switch, look: Look::AssistantSwitch(tile) });
    }
    items
}

/// How far Hide 3D stands from the sheet's round buttons: in a headset about a third of a pill, so that a laser on one is not on the other (round 18's judges: they touched).
pub(super) fn hide_view_gap(facts: &Facts) -> f32 {
    if facts.desktop { 8.0 } else { 18.0 }
}

/// What the sheet's page holds, in N4N0's page's units (1024 x 576).
pub fn sheet_items(sheet: Sheet, facts: &Facts) -> Vec<Item> {
    let mut items = sheet_page_items(sheet, facts);
    if let Some((top, track, _)) = scroll_bar(sheet, facts) {
        // Public Avatars' list is its left part: its bar between it and the side pane.
        let x = match sheet {
            Sheet::PublicAvatars => public_avatars_sheet::BAR_X,
            Sheet::Social => social_sheet::scroll_span(facts).3,
            _ => 1024.0 - SCROLL_BAR_GRAB,
        };
        items.push(Item { action: Action::ScrollBar, rect: r(x, top, SCROLL_BAR_GRAB, track), look: Look::ScrollBar });
    }
    items
}

/// All tools as it comes, which nobody arranged.
pub(super) fn usual_tools(facts: &Facts) -> Vec<Item> {
    // A little less air between its rows than at first: the accessories' rows take it, for two whole lines of what each does at a size that reads (round 18's judges).
    let (x0, y0, gap) = (24.0, 8.0, 10.0);
    let width = 1024.0 - x0 * 2.0;
    // Who comes here has the main features on the wing already, and came for the rest: those have real room and say what they do. The main features stay the largest.
    let small = accessories(facts);
    // Worlds in 3D leads (round 15's judges, mockup-opus-1): the first row taller, what plays in a row of its own controls under its timeline, all of them still
    // there (request 10).
    // What plays a little taller for its row of real buttons, the accessories taller for their larger words (round 16's judges).
    // The first row taller, for its cards' larger words (round 17's judges: Instances' about 10 px).
    let (first_h, second_h) = (182.0, 172.0);
    // One grid for both their rows: four columns on a screen, a short last row ending where its tiles do, so every edge stays on the grid (round 18's judges:
    // three tiles under four, no column lining up). None takes two columns: an accessory would then be larger than a main feature. A headset's many: two
    // even rows.
    // Social is a live tile two columns wide down all their rows (batch 1202: its friends' faces want the room); the accessories fill
    // the columns after it, two rows of them, three past eight (a headset's nine: each keeps the width its words need in every language).
    let small_rows_n = if small.len() <= 8 { 2 } else { 3 };
    let per_row = small.len().div_ceil(small_rows_n).max(1);
    let small_rows = small_rows_n as f32;
    let small_gap = 8.0;
    let small_h = (576.0 - y0 * 2.0 - gap * 2.0 - first_h - second_h - gap - (small_rows - 1.0) * small_gap) / small_rows;
    // Worlds in 3D largest, then what people come for; what plays with all its controls, there, with no page of its own.
    // Instances wider than YouTube: its places' names want the room (round 18's judges: a long one fell to 9 px), YouTube's two lines and a button do not.
    let first_w = ((width - gap * 2.0) * 0.46).round();
    let tube_w = ((width - gap * 2.0) * 0.22).round();
    let rest_w = width - gap * 2.0 - first_w - tube_w;
    let hero = |action, rect, icon, label, line, badge| Item { action, rect, look: Look::Hero { icon, label, line, badge, tint: tool_tint(action) } };
    let row2 = y0 + first_h + gap;
    let mut out = vec![
        hero(Action::Worlds, r(x0, y0, first_w, first_h), icons::GLOBE_HEMISPHERE_WEST, tr("Worlds in 3D"), tr("Search any world. See the ones captured in 3D."), true),
        hero(Action::Page(Target::YouTube), r(x0 + first_w + gap, y0, tube_w, first_h), icons::YOUTUBE_LOGO, "YouTube", if facts.before.is_some() { tr(before_draw::FIND_A_VIDEO) } else { tr("Find a video for this world's player") }, false),
        hero(Action::Page(Target::Instances), r(x0 + first_w + gap * 2.0 + tube_w, y0, rest_w, first_h), icons::CLOCK, tr("Instances"), tr("Where you were lately: go back"), false),
    ];
    let playing = r(x0, row2, first_w + gap + tube_w, second_h);
    out.push(Item { action: Action::Idle, rect: playing, look: Look::NowPlaying });
    out.extend(now_playing_controls(playing, facts));
    out.push(hero(Action::Pictures, r(playing.right() + gap, row2, rest_w, second_h), icons::IMAGES, tr(MEDIA), tr("Your pictures and 3D captures"), false));
    let top = row2 + second_h + gap;
    let columns = per_row + 2;
    let w = (width - small_gap * (columns as f32 - 1.0)) / columns as f32;
    let social = r(x0, top, w * 2.0 + small_gap, small_h * small_rows + small_gap * (small_rows - 1.0));
    out.extend(social_sheet::tile_items(social, facts));
    let x1 = social.right() + small_gap;
    for (i, row) in small.chunks(per_row).enumerate() {
        let y = top + i as f32 * (small_h + small_gap);
        for (c, (action, icon, label)) in row.iter().enumerate() {
            // With our own menus their number is odd at times: the last one takes the empty places after it, its edges on the grid.
            let takes = if facts.before.is_some() && c + 1 == row.len() { per_row - c } else { 1 } as f32;
            out.push(Item { action: *action, rect: r(x1 + c as f32 * (w + small_gap), y, w * takes + small_gap * (takes - 1.0), small_h), look: Look::Small { icon, label, tint: tool_tint(*action) } });
        }
    }
    out
}

pub(super) fn sheet_page_items(sheet: Sheet, facts: &Facts) -> Vec<Item> {
    match sheet {
        Sheet::All => all_tools::items(facts).unwrap_or_else(|| usual_tools(facts)),
        Sheet::Results => {
            let (columns, width, height, top) = video_grid();
            let mut out = Vec::new();
            for i in 0..facts.videos.len() {
                let (c, row) = ((i % columns) as f32, (i / columns) as f32);
                let y = top + row * (height + 12.0) - facts.gallery_scroll;
                if y + height < RESULTS_TOP || y > 576.0 {
                    continue;
                }
                let rect = r(24.0 + c * (width + 12.0), y, width, height);
                out.push(Item { action: Action::Video(i), rect, look: Look::Video(i) });
                // The row's toolbar: Copy link, then Play on hand player (disabled when avatar lacks N4N0) and Drop in world (hidden completely without N4N0).
                let [copy, play, drop] = toolbar(rect, facts.offers_hand_player(), facts.drop_why.visible() && facts.before.is_none());
                out.extend(copy.map(|rect| Item { action: Action::Video(i), rect, look: Look::VideoCopy(i) }));
                out.extend(play.map(|rect| Item { action: Action::VideoPlay(i), rect, look: Look::VideoPlay(i) }));
                out.extend(drop.map(|rect| Item { action: Action::VideoDrop(i), rect, look: Look::VideoDrop }));
            }
            // History before what was searched, where YouTube's search has it beside its field (REQUEST19 2).
            out.push(Item { action: Action::VideoHistory, rect: history_sheet::RESULTS_BUTTON, look: Look::HistoryButton });
            out.push(Item { action: Action::ResultsBack, rect: r(history_sheet::RESULTS_BUTTON.right() + 8.0, 8.0, 448.0, 44.0), look: Look::Back });
            out
        }
        Sheet::Instances => {
            let (x0, y0, height, gap) = (24.0, VISIT_TOP, VISIT_HEIGHT, VISIT_GAP);
            let mut out = vec![Item { action: Action::Idle, rect: r(0.0, 0.0, 1024.0, VISIT_HEAD), look: Look::VisitHead }];
            if facts.invite_vrchat {
                out.push(Item { action: Action::ConnectVrchat, rect: CONNECT_VRCHAT, look: Look::ConnectVrchat });
            }
            for (i, visit) in facts.worlds_visited.iter().enumerate() {
                let y = y0 + i as f32 * (height + gap) - facts.gallery_scroll;
                // Only what shows is laid on the page.
                if y + height < VISIT_HEAD || y > 576.0 {
                    continue;
                }
                // The row itself opens the world's page (F10); its invites lie on top of it and are hit first.
                out.push(Item { action: Action::WorldInfo(i), rect: r(x0, y, 1024.0 - x0 * 2.0, height), look: Look::Visit(i) });
                // The last time at the end, its large button; before it the times before, the newest first: each goes to that instance.
                let right = 1024.0 - x0 - 12.0;
                let width = INVITE_WIDTH;
                // A little under the row's middle: its one label lies over it.
                let top = y + (height - 50.0) / 2.0 + 5.0;
                // Where the person is now is nowhere to be invited to.
                if top >= VISIT_HEAD {
                    if visit.here {
                        out.push(Item { action: Action::Idle, rect: r(right - width, top, width, 50.0), look: Look::HereNow });
                    } else {
                        out.push(Item { action: Action::Invite(i, 0), rect: r(right - width, top, width, 50.0), look: Look::Chip { group: i, visit: 0 } });
                    }
                }
                let shown = visit.earlier.len().min(EARLIER_SHOWN);
                let left = right - width - 8.0 - shown as f32 * (EARLIER_WIDTH + 6.0);
                for n in (0..shown).filter(|_| top >= VISIT_HEAD) {
                    out.push(Item { action: Action::Invite(i, n + 1), rect: r(left + n as f32 * (EARLIER_WIDTH + 6.0), top + 2.0, EARLIER_WIDTH, 46.0), look: Look::Chip { group: i, visit: n + 1 } });
                }
                // Its world's star, before its times (a laser's size), with a VRChat account here.
                if visit.star != VisitStar::None && top >= VISIT_HEAD {
                    out.push(Item { action: Action::Favorite(i), rect: r(left - 8.0 - VISIT_STAR, top + 2.0, VISIT_STAR, 46.0), look: Look::VisitStar(i) });
                }
            }
            // A star's list over the rows, last: hit first.
            if let Some(star) = facts.favorite_choosing.and_then(|i| out.iter().find(|it| it.action == Action::Favorite(i)).map(|it| it.rect)) {
                out.extend(favorite_items(facts, star));
            }
            out
        }
        // A video plays on the sheet as in a player: its picture, then one row of play, where it is and its sound (owner, batch 1218).
        Sheet::Pictures if facts.opened.is_some() && facts.clip.is_some() => clip_items(facts),
        Sheet::Pictures if facts.opened.is_some() => {
            let n = facts.opened.unwrap_or(0);
            // The sheet's own Back closes it first: one way back (round 11's judges found two, one under the other).
            let mut out = vec![Item { action: Action::Idle, rect: r(0.0, 0.0, 1024.0, 576.0), look: Look::BigPicture(n) }];
            // A capture turns in its own frame, its words and next step under it: the arrows beside the frame's middle.
            let turning = turns_on_the_sheet(facts, n);
            // Full: the view and its button back, and nothing else.
            if turning && facts.view_full {
                out.push(Item { action: Action::FullView, rect: full_button(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0))), look: Look::FullView });
                return out;
            }
            let step_y = if turning { TURNING.center().y - 26.0 } else { 262.0 };
            if picture_beside(facts, n, false).is_some() {
                out.push(Item { action: Action::PictureStep(false), rect: r(14.0, step_y, 52.0, 52.0), look: Look::Step(false) });
            }
            if picture_beside(facts, n, true).is_some() {
                out.push(Item { action: Action::PictureStep(true), rect: r(958.0, step_y, 52.0, 52.0), look: Look::Step(true) });
            }
            if turning {
                // Not made yet: nothing to turn, nor to give, and the one button is at the end of the row.
                let made = facts.recent.get(n).is_some_and(|r| r.kind == RecentKind::Capture);
                let rect = if made { SEE_IN_APP } else { SEE_IN_APP.translate(vec2(SHARE_OPENED.right() - SEE_IN_APP.right(), 0.0)) };
                out.push(Item { action: Action::SeeInApp, rect, look: Look::SeeInApp });
                if made {
                    out.push(Item { action: Action::ShareOpened, rect: SHARE_OPENED, look: Look::ShareOpened });
                    out.push(Item { action: Action::FullView, rect: full_button(TURNING), look: Look::FullView });
                }
            }
            out
        }
        Sheet::Pictures => {
            let (x0, gap, y0, h) = (24.0, 10.0, 8.0, GALLERY_TOP - 16.0);
            // One thin row, so that what is on it comes first: its three buttons, and at the end what it shows.
            let width = (1024.0 - x0 * 2.0 - gap * 2.0 - FILTER_ROOM) / 3.0;
            let mut out = Vec::new();
            // Under the buttons, and so under them for the pointer too.
            let (rects, _) = gallery_rects(facts);
            for (i, rect) in rects.iter().enumerate() {
                let rect = rect.translate(vec2(x0, GALLERY_TOP - facts.gallery_scroll));
                if rect.bottom() > GALLERY_TOP && rect.top() < 576.0 {
                    out.push(Item { action: Action::Capture(i), rect, look: Look::Capture(i) });
                }
            }
            // The 3D picture under the laser: its own buttons, over its tile, before the person moves on (batch 1201 B). Only those
            // whole in view, under the toolbar. Suppressed while picking a picture to send from Social.
            if !facts.social_picking {
                if let Some((n, rect)) = facts.gallery_pointed.and_then(|n| rects.get(n).map(|r| (n, r.translate(vec2(x0, GALLERY_TOP - facts.gallery_scroll))))) {
                    let acts = tile_acts(facts, n);
                    for (act, at) in acts.iter().zip(tile_act_rects(rect, acts.len())) {
                        if at.top() >= GALLERY_TOP && at.bottom() <= 576.0 {
                            out.push(Item { action: Action::Tile(n, *act), rect: at, look: Look::TileAct(n, *act) });
                        }
                    }
                }
            }
            if facts.social_picking {
                return out;
            }
            // Without the kit, not two buttons that refuse (all four round 10 judges): one line saying where to add it, and a button there.
            // One place's captures, opened from their tile: their name and how many over them, and the way back to all of them (round 12's judges found only the band said it).
            if let Some(name) = &facts.gallery_set {
                let _ = name;
                out.push(Item { action: Action::Idle, rect: r(x0, y0, 1024.0 - x0 * 2.0, h), look: Look::SetHead });
                return out;
            }
            // A recording starts beside VRChat's camera alone (Enzo, F15): here it says so, and while one runs it is its Stop.
            let record = if stop_shown(facts) { stop_action(facts) } else { Action::Idle };
            if facts.no_camera() {
                // Nothing is taken or recorded on a Mac whose engine does not give VRChat's camera: what it shows alone.
            } else if facts.no_kit {
                // Recording first, as it works; then, quietly, where the kit is (round 11's judges: the banner and its green button were the loudest thing on the sheet).
                out.push(Item { action: record, rect: r(x0, y0, width, h), look: Look::Record });
                out.push(Item { action: Action::AddKit, rect: r(x0 + width + gap, y0, width * 2.0 + gap, h), look: Look::AddKit });
            } else {
                out.push(Item { action: Action::Picture(PhotoMode::People), rect: r(x0, y0, width, h), look: Look::Picture(PhotoMode::People) });
                out.push(Item { action: Action::Picture(PhotoMode::World), rect: r(x0 + width + gap, y0, width, h), look: Look::Picture(PhotoMode::World) });
                out.push(Item { action: record, rect: r(x0 + (width + gap) * 2.0, y0, width, h), look: Look::Record });
            }
            let track = filter_track();
            out.push(Item { action: Action::Filter(GalleryFilter::All), rect: r(track.left() + 4.0, y0 + 4.0, 62.0, h - 8.0), look: Look::Filter(GalleryFilter::All) });
            out.push(Item { action: Action::Filter(GalleryFilter::Captures), rect: r(track.left() + 68.0, y0 + 4.0, track.width() - 72.0, h - 8.0), look: Look::Filter(GalleryFilter::Captures) });
            out
        }
        Sheet::Settings => settings_items(facts),
        Sheet::Tracking => match facts.space.page {
            SpacePage::Cards => space_sheet::items(facts),
            SpacePage::Strengths => tracking_items(facts),
            SpacePage::Buttons => space_buttons::items(facts),
            SpacePage::Ways => ways_sheet::items(facts),
            SpacePage::Avatar => avatar_sheet::items(facts),
            SpacePage::Shows => where_sheet::items(facts),
        },
        Sheet::Mics => mic_items(facts),
        Sheet::Booster => booster_items(facts),
        Sheet::Closing => closing_sheet::items(facts),
        // Home's own controls are its own ([`super::super::launcher`]).
        Sheet::Launcher | Sheet::Arrange => Vec::new(),
        Sheet::Translate => translate_items(facts),
        Sheet::VideoHistory => history_sheet::items(facts),
        Sheet::AvatarGun => avatar_gun_sheet::items(facts),
        Sheet::PublicAvatars => public_avatars_sheet::items(facts),
        Sheet::Social => social_sheet::items(facts),
        Sheet::ServiceStatus => status_sheet::items(facts),
        Sheet::FreeSpace => free_space_sheet::items(facts),
        Sheet::Footprint => footprint_sheet::items(facts),
        Sheet::Problem => problem_sheet::items(facts),
        Sheet::Menu | Sheet::Worlds => Vec::new(),
    }
}
