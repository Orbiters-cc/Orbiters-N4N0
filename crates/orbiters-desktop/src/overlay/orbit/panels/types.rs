//! Panel data types: actions, sheets, picks, gallery entries, and per-frame facts.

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

/// A 3D picture's own buttons on its tile of the Pictures sheet, in a headset (batch 1201 B, Enzo: "when hovering a 3D picture
/// thumbnail, show buttons 'Around me', 'small view', 'Share to ..' and when it's showing, 'Hide'"): over its picture while a
/// laser is on it ([`tile_acts`], [`tile_act_rects`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TileAct {
    /// It shows around the person.
    Around,
    /// It shows small before the person.
    Small,
    /// Share to …: N4N0's History on the sheet, its friends to choose.
    Share,
    /// It goes (only on the one showing).
    Hide,
    /// A recording with no 3D yet: made now, once they leave VR, or not (batch 1235).
    Make(Make),
}

/// What is asked for the 3D of a capture from VR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Make {
    /// On another of the person's computers, by its key ([`crate::made_on::key`]; batch 1236).
    Away(u64),
    Now,
    AfterVr,
    Stop,
}

/// While All tools is arranged: how the menus look, the last change taken back, done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArrangeDo {
    Look,
    Undo,
    Done,
}

/// What pressing something does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Home, our own Quick Menu's first page.
    Launcher,
    /// All tools' panels put where the person wants them (batch 1314).
    ArrangeTools,
    /// What the head has while they are ([`ArrangeDo`]).
    Arranging(ArrangeDo),
    /// On a widget of All tools: a world's page, an automation run, an avatar put on, a saved state of the avatar applied. An automation by its own number, the rest by
    /// their place among what the widget lists ([`super::all_tools::WidgetFacts`]).
    WidgetWorld(u16),
    WidgetRun(u64),
    WidgetAvatar(u16),
    WidgetState(u16),
    /// On our own wheel, or under our own Quick Menu, before VRChat has an instance.
    Before(crate::overlay::orbit::before::Pick),
    /// One of a 3D picture's buttons on its tile (its place in the gallery).
    Tile(usize, TileAct),
    /// The sheet and all with it away for a moment, or back.
    Peek,
    /// The FPS booster's sheet.
    Booster,
    /// The avatar gun's picker; an avatar of it pressed (its place in the page's list), Try again.
    AvatarGun,
    AvatarGunPick(usize),
    AvatarGunRetry,
    /// Public Avatars ([`public_avatars_sheet`]): the sheet; an avatar pressed (its place in the page's tiles); a list's Show
    /// more; Try again; the search field; a key of its keyboard (space included), Backspace, Search; the platform and rank
    /// chips; Equip.
    PublicAvatars,
    PublicAvatarPick(usize),
    PublicAvatarMore(crate::public_avatars::Kind),
    PublicAvatarRetry,
    PublicAvatarField,
    PublicAvatarKey(char),
    PublicAvatarBackspace,
    PublicAvatarClear,
    PublicAvatarDone,
    PublicAvatarPlatform,
    PublicAvatarRank,
    /// The last-upload chip, the order chip, the maker in the pane (their avatars), the maker's chip (taken off).
    PublicAvatarWithin,
    PublicAvatarSort,
    PublicAvatarMaker,
    PublicAvatarMakerClear,
    PublicAvatarEquip,
    /// Undo after Equip: the avatar worn before put back (batch 1216 [14]).
    PublicAvatarUndo,
    PublicAvatarFavorites,
    PublicAvatarFavorite(usize),
    PublicAvatarFavoritePage(bool),
    PublicAvatarFavoritesRefresh,
    /// Live translation's sheet.
    Translate,
    /// The sheet of settings for these menus, and something chosen on it.
    Settings,
    Set(Pick),
    /// 3D world search.
    Worlds,
    /// A 3D picture of people, of the world.
    Picture(PhotoMode),
    /// The next 3D picture's length, the next of 1, 4 and 8 s (Enzo, 2026-11-16: from the camera's tools, without the Capture page).
    PictureLength,
    /// A 3D picture's timer, to the next of off, 3, 5 and 10 s (Enzo 2026-12-03).
    PictureTimer,
    /// Starts a recording: only beside VRChat's camera, whose picture it records (Enzo, F14 and F15).
    Record,
    /// Stops the recording under way. Nothing that shows it ever starts one (Enzo, F13).
    StopRecording,
    /// The camera's QR code: looks for one through VRChat's camera, or stops looking.
    CameraQr,
    /// The camera's Links button (batch 1215): reads the text the camera sees once and lists the links in it; pressed again while they
    /// show (or while it reads), they go.
    CameraLinks,
    /// One of the links read, by its place in the list: opened as a QR code's link.
    CameraLinkOpen(usize),
    /// The links' list put away.
    CameraLinksClose,
    /// "Keep the picture" a QR code was read in, rather than to the Recycle Bin.
    CameraPictureKeep,
    /// Quick normal video recording (.mp4) from VRChat's camera (or desktop window): starts or stops.
    CameraVideo,
    /// "Record 1st person video" beside VRChat's camera (batch 1233): starts one, or stops it.
    CameraFirstPerson,
    /// The videos' microphone on or off (batch 1246), before a video or during it.
    VideoMic,
    /// Opens or closes the framing guide picker beside/above VRChat's camera.
    CameraFraming,
    /// Selects a framing guide overlay (or None) over VRChat's camera viewfinder.
    FramingSet(orbiters_core::video::FramingGuide),
    /// Toggles cropping recorded video to the active framing guide.
    FramingCropToggle,
    /// In a headset's camera cluster (batch 1206): a timer's chip (seconds, 0 off), a length's chip, "…" (the rest of the timer's arc:
    /// Off and Record), and where the tools float (over the camera, or above a hand). Its round Reposition button is [`Action::CameraReposition`].
    PictureTimerSet(u32),
    PictureLengthSet(orbiters_core::settings::Photo3dLength),
    CameraMore,
    CameraToolsOn(orbiters_core::settings::CameraToolsOn),
    /// Puts on the public demo avatar, which has the capture kit.
    DemoAvatar,
    /// Lining our tools up with VRChat's camera by hand: begins it, or ends it and keeps where they are for the avatar worn (batch 1129 J).
    CameraLineUp,
    /// While lining up: back to what was measured for the avatar worn, the person's lining up forgotten (round 2).
    CameraLineUpReset,
    /// Reposition: markers on the camera for under a second, and the tools put exactly on VRChat's camera by what the eye sees of both
    /// (`camera_reposition`). A workaround to the drift, pressed when the tools sit off it.
    CameraReposition,
    /// "Grab to drag" (batch 1235): held by the trigger or the grip, all the camera's tools go with that hand (`vr.rs`, `tools_drag`).
    CameraDrag,
    CameraDismiss,
    /// The page a code opened: to the computer's browser, away, or the pointer on it.
    WebOpen,
    WebClose,
    WebPage,
    /// The page over the camera opened again (it was slow or failed).
    WebRetry,
    /// Toggles keeping sitting / laying locomotion state across avatar switches (synced with `n4n0.carry_pose`).
    KeepPoseToggle,
    /// A page of N4N0's menu on the sheet.
    Page(Target),
    /// Everything, on the sheet.
    All,
    /// 3D pictures and captures, on the sheet.
    Pictures,
    /// Fast walk on or off.
    FastWalk,
    /// All tools' corner (batch 1201 C): VRChat's servers as status.vrchat.com says, and what Orbiters - N4N0 takes of memory; a
    /// press opens their sheet (round 5: [`status_sheet`], [`footprint_sheet`]).
    ServiceStatus,
    Footprint,
    /// The closing effects' page, from Appearance on the sheet of settings.
    Closing,
    /// The bug over every page: "Report a problem" ([`super::problem_sheet`]), and what its page offers.
    Problem,
    ProblemWhat(crate::problem_report::What),
    ProblemField,
    ProblemMic,
    ProblemPicture,
    ProblemSend,
    ProblemAgain,
    ProblemType(char),
    ProblemBackspace,
    ProblemKeysAway,
    /// Free space shortcut in the sheet's head row (batch 1212): Quick clean and Move VRC pics.
    FreeSpace,
    /// "Record 1st person video" above the pages (batch 1214): starts one, or stops the video recording.
    RecordView,
    FreeSpaceTab(FreeSpaceTab),
    FreeSpaceSelectAll,
    FreeSpaceSelectNone,
    FreeSpaceToggleRow(usize),
    FreeSpaceToggleCaptures,
    FreeSpaceAge(u32),
    FreeSpaceToggleCapture(usize),
    FreeSpaceClean,
    FreeSpaceMovePick(usize),
    FreeSpaceMoveGo,
    /// The status sheet's Open on your computer, and its Retry.
    StatusPage,
    StatusRetry,
    /// The footprint sheet's tabs: its programs' rows (none), or a graph of the last five minutes.
    FootprintView(Option<crate::live_graph::LiveView>),
    /// The footprint sheet's Turn off beside a row's reason line ([`footprint_sheet`], batch 1213).
    FootprintOff(crate::footprint_view::TurnOff),
    /// All tools' VRChat cache tile: measured, then cleaned at the second press while VRChat is closed (controller/vrchat_cache.rs).
    /// All tools' Quit everything: VRChat, then SteamVR, at the second press (controller/quit_all.rs).
    QuitAll,
    QuitStage(crate::parts::quit_all::Stage),
    QuitCancel,
    /// The update button: the first press asks, the second installs it ([`crate::update_offer`]).
    Update,
    /// The link of what plays: to the clipboard, and into the world as a card. N4N0's menu's own, `Target::CopyPlaying` and `Target::DropPlaying`.
    PlayingLink(Target),
    /// What the computer plays.
    PlayPause,
    Previous,
    Next,
    /// Talks to N4N0 while held.
    Talk,
    /// The Orbiters window.
    /// A capture's 3D on the sheet, to the whole page and back.
    FullView,
    /// The capture opened on the sheet, in Orbiters' own 3D viewer.
    SeeInApp,
    /// The capture opened on the sheet, to friends: N4N0's own share page, on the sheet too (batch 1222).
    ShareOpened,
    /// The 3D picture just taken, on the sheet in 3D: from its share buttons beside VRChat's camera, on a screen (batch 1222).
    ShareSee(u64),
    /// Its 3D: now, once they leave VR, or not.
    ShareMake(u64, Make),
    /// No capture kit on this avatar: the Orbiters window to the front on Unity projects, its dialog that adds N4N0 open on the avatar worn
    /// when a listed project holds it, else asking which (batch 1209, [`crate::backend::add_n4n0_page`]).
    AddKit,
    /// Previous instances, an invite only the person's own VRChat account can send: the Orbiters window, at Settings,
    /// VRChat account, to connect it (REQUEST20 4).
    ConnectVrchat,
    /// Moves in what plays: where is the pointer's.
    Timeline,
    /// A tile of the gallery: a capture shows in 3D, a picture large.
    Capture(usize),
    /// What the gallery shows.
    Filter(GalleryFilter),
    /// From the picture shown large, back to the gallery; to the picture after it, or before.
    PictureBack,
    ClipToggle,
    ClipSeek,
    ClipVolume,
    PictureStep(bool),
    /// Captures show small before the person, or around them.
    SmallView(bool),
    /// The 3D view goes.
    HideView,
    /// The scroll bar: where it is grabbed.
    ScrollBar,
    /// Starts or stops listening to the person.
    TalkToggle,
    /// The switch on the corner of Ask N4N0's tiles: N4N0's assistant on or off, the setting of Settings › N4N0 (Enzo,
    /// 2026-11-16: "a little switch on the corner of the feature tile, so I can immediately disable it").
    AssistantSwitch,
    /// N4N0 forgets this conversation.
    NewConversation,
    /// The answer to what N4N0 asked to do (REQUEST20 6): yes, or no; the same as saying it.
    AskAnswer(bool),
    /// Retry of N4N0's last failed message (Ask N4N0's page).
    RetryTurn,
    /// Ask N4N0's page shows what N4N0 did (its action log), or the conversation again.
    TalkActions,
    /// The button of a card under an answer (batch 1129 I): the `j`-th thing the `i`-th line names ([`talk_card_act`]).
    TalkCard(usize, usize),
    /// A YouTube result, the `n`-th: its link, for the world's player.
    Video(usize),
    /// A YouTube result as a card dropped in the world.
    VideoDrop(usize),
    /// A YouTube result played on the hand player (batch 1214).
    VideoPlay(usize),
    /// Back to searching.
    ResultsBack,
    /// YouTube's History (REQUEST19 2): the page of the videos played in worlds, or back from it while it shows.
    VideoHistory,
    /// A video of History, the `n`-th, the latest first: its link to the clipboard; a card of it dropped in the world.
    HistoryCopy(usize),
    HistoryDrop(usize),
    /// History's row `n` played on the hand player (batch 1214).
    HistoryPlay(usize),
    /// Invites the person to a world's instance: the group's, and which of its visits.
    Invite(usize, usize),
    /// A world of the Instances sheet (its row): its page, as the 3D worlds sheet shows a world (Enzo, VR feedback F10). Never an invite.
    WorldInfo(usize),
    /// A world of the Instances sheet's star: its list of the person's VRChat favorite lists to choose from, or the way to take it out (batch 1206; it put
    /// the world in the first list with room before, Enzo: "I would like it to let the choice to the user").
    Favorite(usize),
    /// On that list: the favorite list of this place in VRChat's order, chosen.
    FavoriteList(usize),
    /// On that list, for a world in the favorites already: take it out.
    FavoriteRemove,
    /// Anywhere else on the page while that list shows: it goes, nothing else is pressed.
    FavoriteAway,
    /// The computer's volume up or down, and muted or not.
    Volume(bool),
    /// The volume's level, grabbed and dragged along as the timeline is (Enzo, 2026-11-16): where the pointer is.
    VolumeBar,
    Mute,
    /// The microphones' page: what a press on one chooses it for.
    MicFor(MicUse),
    /// A microphone chosen for that; `None`: the one that follows VRChat's, or Windows' default.
    MicPick(Option<usize>),
    /// N4N0 hears nothing from its microphone: the one that does, at once, or the page of microphones.
    TalkMic,
    /// Back to the last screen.
    Back,
    /// The sheet goes.
    CloseSheet,
    /// The parts go for this opening of VRChat's menu.
    Hide,
    /// Right after a 3D picture, beside VRChat's camera (REQUEST13): "Share to …" and "Share publicly" for the picture
    /// whose id they name, the first time's question answered or put away, the buttons put away.
    ShareTo(u64),
    SharePublic(u64),
    ShareConfirm(u64),
    ShareCancelConfirm,
    ShareDismiss(u64),
    /// A share of that picture still waiting for its 3D view, called off (`true`: the public one): nothing is sent (batch 1201 B round 2).
    ShareWaitCancel(u64, bool),
    /// "Share 3D capture" under the wing (REQUEST18 3) for the capture whose id it names, the first time's question answered
    /// yes for it, or put away.
    ShareHere(u64),
    ShareHereYes(u64),
    ShareHereNo,
    /// Its cross: put away for that capture (batch 1201 B round 2).
    ShareHereClose(u64),
    /// The friends' chooser: a friend (by their identity, `share_sheet::person_key`), a page on, Send for the picture, its
    /// close, its loading again.
    ChooserPerson(u64),
    ChooserPage(bool),
    ChooserSend(u64),
    ChooserClose,
    ChooserRetry,
    /// Social (batch 1201 D): its window (on its last conversation), a conversation opened from the quick menu's row (its
    /// window comes too), one of its list picked, its list's page, Boop, Invite, Invite request, Write (the keyboard page),
    /// their instances or the conversation, what a message goes with.
    Social,
    SocialOpen(SocialKey),
    SocialPick(SocialKey),
    SocialWorld(u64, u64),
    SocialBoop,
    SocialInvite,
    SocialRequest,
    SocialWrite,
    SocialInstances(bool),
    SocialWith(bool),
    /// The composer (batch 1202): a key of the page's keyboard, Backspace, the keys put away, Send, the microphone for the field, a
    /// picture to join to the message and its removal.
    SocialType(char),
    SocialBackspace,
    SocialKeysAway,
    /// The search over Social's people (batch 1202 round 5): typing in it, and emptying it.
    SocialFind,
    SocialFindClear,
    SocialSend,
    SocialMic,
    SocialAttach,
    SocialDetach,
    /// A message pressed (selected, or no longer), copied, reported: the report's reason, its surrounding messages, sent or not.
    SocialSelect(SocialSel),
    SocialDeselect,
    SocialCopy,
    SocialReport,
    SocialReason(usize),
    SocialInclude,
    SocialReportSend,
    SocialReportCancel,
    /// Social presence heatmap (batch 1211): expand/collapse under a friend's head, and switch its period.
    SocialHeatmapToggle,
    SocialHeatmapPeriod(orbiters_core::presence_history::Period),
    /// Social's friends list: only the friends with N4N0, or all of them (batch 1213).
    SocialWithN4n0,
    /// "Want to play with you" (batch 1211): activate/refresh for the open friend, stop, or silently dismiss a grid tile.
    SocialPlayIntentSet,
    SocialPlayIntentStop,
    SocialPlayIntentDismiss(u64),
    /// Nothing: a place the pointer can be on.
    Idle,
}

/// What is on the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    All,
    Pictures,
    /// A page of N4N0's menu.
    Menu,
    /// 3D world search.
    Worlds,
    /// Where the person was, a row for each world.
    Instances,
    /// YouTube's results, all in one list.
    Results,
    /// How these menus lie, move, sound and look.
    Settings,
    /// VR settings: the space calibration, the space drag, and tracking smoothing with its strengths in milliseconds.
    Tracking,
    /// Microphones: what each hears, and which is used for what.
    Mics,
    /// The FPS booster's slider, and what it measured.
    Booster,
    /// Live translation: on or off, who translates, into what.
    Translate,
    /// The videos the worlds' players played (REQUEST19 2), from YouTube's page: the window's Videos tab's list.
    VideoHistory,
    /// The avatar gun's picker: the avatars of the account's favourite lists.
    AvatarGun,
    /// Public Avatars: a gallery of public avatars to wear.
    PublicAvatars,
    /// Social (batch 1201 D): the conversations, one open, their instances.
    Social,
    /// VRChat's servers in detail, from All tools' corner pill (batch 1201 C round 5).
    ServiceStatus,
    /// What Orbiters takes of the computer, from All tools' memory pill (batch 1201 C round 5).
    Footprint,
    /// Free space (Quick clean and Move VRC pics), from the sheet's head row (batch 1212).
    FreeSpace,
    /// "Report a problem", from the bug over every page (batch 1235).
    Problem,
    /// What a menu does as it closes, from Appearance on the sheet of settings (batch 1235).
    Closing,
    /// Home, the launcher: our own Quick Menu's first page before VRChat (batch 1291).
    Launcher,
    /// All tools being arranged (batch 1314).
    Arrange,
}

/// What can be chosen on the sheet of settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Layout(OrbitLayout),
    Motion(VrMotion),
    Theme(MenuLook),
    /// One of [`SWATCHES`].
    Swatch(usize),
    /// Where on the bar of colours the pointer is: the menus' colour, or the fire's on its own page.
    Hue,
    /// What a menu does as it closes, and the colour of its fire: one of `OrbitSettings::FIRES`.
    Closing(orbiters_core::settings::ClosingEffect),
    FireSwatch(usize),
    /// The retro look leaves pictures in their colours.
    Pictures(bool),
    /// The next sound device, or the one before.
    Sound(bool),
    /// The next place in the language picker, or the one before.
    Language(bool),
    /// The page's size (All tools and the other pages), a step larger or smaller, where it shows (batch 1202 round 3).
    PageSize(bool),
    /// How the pages are drawn: Optimized or Best look (batch 1213).
    Rendering(orbiters_core::settings::MenuRendering),
    /// Your voice in recordings, on or off.
    VoiceOn(bool),
    /// Something on VR settings' sheet.
    Space(SpacePick),
    /// Tracking smoothing on or off.
    Smoothing(bool),
    /// The calibration check: two minutes recorded, or stopped (`calcheck`, batch 1227).
    CalibrationCheck(bool),
    /// 3D picture timings: on, a line of what 3D pictures cost in Orbiters' logs every ten seconds, or off (Advanced calibration, batch 1229).
    SplatTimings(bool),
    /// Line the camera's tools up with VRChat's camera, where they show next in VR (Advanced calibration, batch 1227 D round 3): asked through
    /// the fits' file, as the window's Settings asks it.
    LineUpCamera,
    /// Along a smoothing slider.
    SmoothingBar(Smoothed),
    /// The tiles' two smoothings back to the values measured to match VRChat (REQUEST21).
    SmoothingReset,
    /// Something on the FPS booster's sheet.
    Booster(BoosterPick),
    /// Something on Translation's sheet.
    Translate(TranslatePick),
}

/// The colours to choose from at a press.
pub const SWATCHES: [[u8; 3]; 8] = [[0x00, 0xda, 0x6d], [0x2b, 0xd9, 0xc8], [0x4f, 0x89, 0xff], [0xbd, 0x65, 0xff], [0xff, 0x5c, 0xa8], [0xff, 0x4d, 0x6d], [0xff, 0x8a, 0x3d], [0xf5, 0xc8, 0x4f]];

/// A result of a YouTube search, as its list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoTile {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration: Option<String>,
    pub picture: Option<TextureId>,
}

/// An invite, as its button shows it right away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteChip {
    Asking,
    Sent,
    Failed,
}

/// Where talking with N4N0 stands: what its button shows, so that it is clear as day.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TalkNow {
    /// Pressed, it listens until pressed again (the person took over from automatic, F24).
    #[default]
    Ready,
    /// Asked to listen and not hearing yet, with what it waits for: never shown as listening (batch 1235).
    GettingReady(&'static str),
    /// Automatic: listening for the person to start talking (F24).
    Waiting,
    /// It hears: with how loud the microphone is, 0 to 1.
    Listening(f32),
    /// It listens and nothing at all comes from the microphone ([`Facts::talk_mic`]).
    Silent,
    /// It listens no more: nothing came from the microphone. Pressed, it listens again.
    Unheard,
    /// The sentence is over; its words are being made out.
    Finalizing,
    /// The sentence is over; the speech recogniser is still being loaded (its first sentence, or after a long while).
    Loading,
    Thinking,
    /// Automatic waits while N4N0 answers aloud or waits for an approval; then it listens again.
    Paused,
    /// Signed out of Orbiters: nothing to answer as, said before a word (F23). Pressed, it signs in.
    SignIn,
    /// The microphone or the speech worker stopped. Pressed, it tries again.
    Failed,
    /// It cannot now, and why.
    Off(&'static str),
    /// The person switched N4N0's assistant off. Pressed, it is on again.
    AssistantOff,
}

pub use crate::drop_link::{DropWhy, NEEDS_N4N0};

/// A world the person was in, with its instances: how the Instances sheet shows them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WorldVisit {
    pub world_id: String,
    pub name: String,
    /// The last time: who may join, where, when.
    pub line: String,
    /// VRChat's location of the last time.
    pub location: String,
    /// The person is in that very instance now.
    pub here: bool,
    /// The times before: location, and how long ago.
    pub earlier: Vec<(String, String)>,
    pub picture: Option<TextureId>,
    /// Its world's star: in the person's VRChat favorites or not (none without a VRChat account here).
    pub star: VisitStar,
}

/// One of the person's VRChat world favorite lists, as a star's list shows it (batch 1206).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FavoriteList {
    /// The name the person gave it in VRChat.
    pub name: String,
    /// How many worlds it holds, of [`orbiters_core::vrchat_api::WORLD_GROUP_MOST`].
    pub held: usize,
}

impl FavoriteList {
    pub fn full(&self) -> bool {
        self.held >= orbiters_core::vrchat_api::WORLD_GROUP_MOST
    }
}

/// A world's star on the Instances sheet (batch 1129 D), as the VRChat account signed in here has it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum VisitStar {
    /// No VRChat account here: no star.
    #[default]
    None,
    /// Being read, or not read (and why).
    Unknown(Option<String>),
    Off,
    /// In the list of this name.
    On(String),
    /// A press under way.
    Busy,
}

/// What the panels show of a recent capture.
/// What a tile of the gallery is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecentKind {
    /// A capture that can show in 3D.
    #[default]
    Capture,
    /// A capture with no 3D made of it (yet).
    NoView,
    /// One of VRChat's pictures.
    Picture,
    /// A video recorded by N4N0 (batch 1213): it plays in the Orbiters window.
    Video,
}

/// What the gallery shows, of what is on this computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GalleryFilter {
    #[default]
    All,
    /// Only captures, as Enzo asked: "we can have a filter to only show the 3D ones".
    Captures,
}

/// The gallery's columns: three, so a tile's name and when it was taken show whole (round 14's judges: four across cut both, the date first).
pub(in crate::overlay::orbit) const GALLERY_COLUMNS: usize = 3;
pub(super) const GALLERY_GAP: f32 = 12.0;

/// The gallery's tiles and where each lies, made once when they change. Tens of thousands of pictures are nothing unusual, and this goes around with the facts each frame: it is
/// compared by being the same list.
#[derive(Clone, Debug, Default)]
pub struct Gallery(pub(super) std::sync::Arc<GalleryList>);

#[derive(Debug, Default)]
pub(super) struct GalleryList {
    pub(super) items: Vec<Recent>,
    pub(super) rects: Vec<Rect>,
    pub(super) height: f32,
}

impl Gallery {
    /// The gallery with nothing in it, the same one every time it is asked for: what the facts hold off the gallery's sheet. As a new [`Gallery::default`] in everything but
    /// that two of these compare as the same.
    pub fn none() -> Self {
        static NONE: std::sync::OnceLock<Gallery> = std::sync::OnceLock::new();
        NONE.get_or_init(Gallery::default).clone()
    }

    /// Every tile one size, three a row, in the gallery and in a set opened from it alike: one shape for photo and capture (round 13's judges: rows of four photos beside
    /// rows of three captures), and no row stretched to fill (round 14's judges: a set's last tile came out wider). A tall picture is cropped rather than a sliver.
    /// The layout chosen in the app does not change it: with one shape, its layouts would all come to this.
    pub fn new(items: Vec<Recent>, layout: orbiters_core::settings::GalleryLayout) -> Self {
        Self::shaped(items, layout, false)
    }

    /// `few`: a set opened from the gallery. Four or fewer lie two a row, as large as the sheet holds them: three a row left half of it empty (round 15's judges).
    pub fn shaped(items: Vec<Recent>, layout: orbiters_core::settings::GalleryLayout, few: bool) -> Self {
        let _ = layout;
        if items.is_empty() {
            return Self::default();
        }
        // A little room under the toolbar: the first row read as cut under it.
        const UNDER_THE_TOOLBAR: f32 = 10.0;
        let columns = if few && items.len() <= 4 { 2 } else { GALLERY_COLUMNS };
        let mut wide = (1024.0 - 48.0 - GALLERY_GAP * (columns - 1) as f32) / columns as f32;
        let rows = items.len().div_ceil(columns);
        if columns == 2 {
            // Every row in view at once.
            let room = 576.0 - GALLERY_TOP - UNDER_THE_TOOLBAR - 8.0 - GALLERY_GAP * (rows - 1) as f32;
            wide = wide.min(room / rows as f32 * 16.0 / 9.0);
        }
        let high = wide * 9.0 / 16.0;
        let left = (1024.0 - 48.0 - (wide * columns as f32 + GALLERY_GAP * (columns - 1) as f32)) / 2.0;
        let rects: Vec<Rect> = (0..items.len())
            .map(|i| {
                let (row, column) = (i / columns, i % columns);
                Rect::from_min_size(pos2(left + column as f32 * (wide + GALLERY_GAP), UNDER_THE_TOOLBAR + row as f32 * (high + GALLERY_GAP)), vec2(wide, high))
            })
            .collect();
        let height = UNDER_THE_TOOLBAR + rows as f32 * (high + GALLERY_GAP) - GALLERY_GAP;
        Self(std::sync::Arc::new(GalleryList { items, rects, height }))
    }
}

impl PartialEq for Gallery {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for Gallery {
    type Target = [Recent];
    fn deref(&self) -> &[Recent] {
        &self.0.items
    }
}

impl FromIterator<Recent> for Gallery {
    fn from_iter<I: IntoIterator<Item = Recent>>(items: I) -> Self {
        Self::new(items.into_iter().collect(), Default::default())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recent {
    pub dir: PathBuf,
    pub title: String,
    /// "3D picture, 2 h ago".
    pub state: String,
    /// Reconstructed so far, while it is.
    pub progress: Option<f32>,
    pub picture: Option<TextureId>,
    /// Its width over its height, 0 when not known.
    pub aspect: f32,
    pub kind: RecentKind,
    /// How many captures of one place this tile stands for: more than one opens to them.
    pub count: usize,
}

impl Recent {
    pub(super) fn shape(&self) -> f32 {
        if self.aspect > 0.0 { self.aspect } else { 16.0 / 9.0 }
    }
}

/// How a line of N4N0's action log went, as its mark shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TalkTone {
    #[default]
    Done,
    /// Waits for the person's yes, or a page was offered.
    Waiting,
    /// Not done: refused, failed.
    Wrong,
    /// The person said no.
    Declined,
}

/// A line of N4N0's action log (REQUEST20 6), its words ready in the person's language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TalkLogRow {
    pub said: String,
    /// How it went, in a word or two.
    pub outcome: String,
    /// When, and how ("offline", "needs your yes").
    pub detail: String,
    pub tone: TalkTone,
}

/// All tools' corner and its two tiles of batch 1201 C.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Corner {
    pub service: crate::controller::vrchat_service::Health,
    /// The first incident or maintenance under way, by the status page's name.
    pub incident: Option<String>,
    /// Orbiters - N4N0's share of the computer's processor (percent of the whole, all its processes together), while it is
    /// measured, and of its graphics card when Windows' counters give it (round 8, Enzo: "put the CPU and GPU % usage and no
    /// ram or Vram"). Its memory is in the footprint sheet the pill opens.
    pub cpu_percent: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub quit: crate::controller::quit_all::State,
    pub quit_selection: crate::parts::quit_all::Selection,
    /// What runs of what it closes ([`quit_expand::running_in_headset`]).
    pub running: crate::parts::quit_all::Selection,
    pub quit_said: Option<String>,
    /// The tile pressed once, waiting for its second press.
    pub armed: Option<Action>,
    /// "Show record button in overlay" (batch 1214): the first-person video's button, leftmost of the floating pills, and what it
    /// shows; `None` while the setting is off.
    pub record: Option<RecordPill>,
}

/// The overlay's record button: at rest a round button, while a video records its time and Stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecordPill {
    pub recording: bool,
    pub seconds: u64,
    /// Its microphone, a button of its own beside it.
    pub mic: Option<crate::state::VideoMic>,
}

/// From tab to tab the lit pill slides along the head (docs/overlay-design.md, Motion): the two tabs' places in the head, their colours, and how far
/// it has come, 0 to 1. Only the head is painted for it; the page changes once, when it is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabSlide {
    pub from: Rect,
    pub to: Rect,
    pub hues: [Color32; 2],
    pub at: f32,
    /// Said to the paint worker with a step of it, never kept: nothing else of the sheet is to be painted with this step, so the page's picture stays as it
    /// was painted and the head alone is painted ([`super::page_painter`]).
    pub alone: bool,
}

impl TabSlide {
    /// Between the tab lit before and the one lit now, where the sheet's head has them. None where either has no tab there.
    pub fn between(facts: &Facts, sheet_width: f32, before: Action, now: Action) -> Option<TabSlide> {
        let tabs = head(facts, sheet_width).tabs;
        let place = |action: Action| tabs.iter().find(|tab| tab.action == action).map(|tab| tab.rect);
        Some(TabSlide { from: place(before)?, to: place(now)?, hues: [cell_tint(before), cell_tint(now)], at: 0.0, alone: false })
    }

    /// From where `rolling`, not home yet, has the pill now, in the colour it has there: a third tab pressed within the slide's time. From the tab it was
    /// going to, the pill jumped there first (review of 2b8b3f69).
    pub fn from_where(self, rolling: &TabSlide) -> TabSlide {
        let (from, hue) = rolling.now();
        TabSlide { from, hues: [hue, self.hues[1]], ..self }
    }

    /// Where the pill is now and its colour: fast at first, slowing into its place, never past it.
    pub fn now(&self) -> (Rect, Color32) {
        let eased = 1.0 - (1.0 - self.at.clamp(0.0, 1.0)).powi(3);
        (Rect::from_min_max(self.from.min.lerp(self.to.min, eased), self.from.max.lerp(self.to.max, eased)), theme::mix(self.hues[0], self.hues[1], eased))
    }
}

/// The tab lit in the sheet's head, with a sheet up whose head has tabs: All tools' has none (its tiles lie right under it), so nothing slides from it or to it.
pub fn lit_tab(facts: &Facts) -> Option<Action> {
    if matches!(facts.sheet, None | Some(Sheet::All)) {
        return None;
    }
    HEAD_TOOLS.iter().map(|tool| tool.0).find(|action| tab_lit(facts, *action))
}

/// A video of Media playing on the sheet: its latest picture and size, what it is doing, where it is and how loud (0 to 1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub picture: Option<TextureId>,
    pub size: [usize; 2],
    pub playing: bool,
    pub loading: bool,
    pub failed: bool,
    pub ended: bool,
    pub sound: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f32,
}

/// What the panels show of Orbiters' state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// The menus are our own: the avatar is worn and VRChat has no instance yet.
    pub before: Option<crate::overlay::orbit::before::Shown>,
    /// All tools' corner and its two tiles of batch 1201 C.
    pub corner: Corner,
    /// The update button, while there is an update to tell of.
    pub update: Option<crate::update_offer::Offer>,
    /// VRChat's status, while its sheet shows (round 5).
    pub status: crate::parts::vrchat_service::Status,
    /// Orbiters' footprint, while its sheet shows (round 5).
    pub footprint: footprint_sheet::FootprintFacts,
    /// The report being written, while its page shows.
    pub problem: problem_sheet::ProblemFacts,
    pub recording: bool,
    /// Seconds of the recording under way.
    pub recording_seconds: Option<u32>,
    /// Starting, stopping, or a picture's flight under way: Record does nothing now.
    pub capture_busy: bool,
    /// Seconds to a 3D picture being taken.
    pub countdown: Option<u32>,
    /// A 3D picture flies now.
    pub picture_flying: bool,
    /// Which the last press asked for: its button shows the countdown.
    pub picture_mode: Option<PhotoMode>,
    /// The cell whose second ring is out: it stays lit while the pointer is on that ring (round 18's pre-check: Pictures unlit while 3D people was pointed).
    pub bloomed: Option<Zone>,
    /// The newest captures, at most six.
    pub recent: Gallery,
    /// The set of one place's captures open in the gallery, by its name.
    pub gallery_set: Option<String>,
    /// What the gallery shows; whether it is still being read; the picture shown large, and its picture; each tile on the page's words (its number, its state, how far made) and picture.
    pub gallery_filter: GalleryFilter,
    pub gallery_reading: bool,
    /// Choosing a picture to attach to a Social invite/request: only sendable flat photos show, and capture/filter controls hide.
    pub social_picking: bool,
    pub opened: Option<usize>,
    /// A capture opened in 3D fills the whole sheet's page (Enzo's full-screen button), its words and arrows away.
    pub view_full: bool,
    pub opened_picture: Option<TextureId>,
    pub clip: Option<Clip>,
    /// A capture shown on the sheet in 3D, on the desktop: how far it is, and its picture now.
    pub opened_view: Option<OpenedView>,
    /// The closing effects' page.
    pub closing: ClosingFacts,
    /// What the widgets of All tools show, when somebody arranged it or does; none for the page as it comes (batch 1314).
    pub widgets: Option<std::sync::Arc<super::all_tools::WidgetFacts>>,
    /// Their pictures of worlds and avatars, by id.
    pub widget_pictures: Vec<(String, TextureId)>,
    /// A change made while arranging can be taken back.
    pub can_undo: bool,
    /// Home's picture, on our own Quick Menu's first page (or the map of All tools).
    pub launcher: Option<TextureId>,
    /// The gallery's tiles whose 3D is being made (how far) or waits to be (none): on a screen a press opens one, and it turns there once it is made (batch 1222).
    pub recent_making: Vec<(usize, Option<f32>)>,
    /// Those of them that wait for the end of VR.
    pub recent_later: Vec<usize>,
    /// Those of them another computer makes.
    pub recent_away: Vec<usize>,
    /// The other computer that can make one now, or makes one: its key and its name.
    pub make_away: Option<(u64, String)>,
    /// The world's player's video's own picture.
    pub world_video_picture: Option<TextureId>,
    pub recent_words: std::sync::Arc<Vec<(usize, String, Option<f32>)>>,
    pub recent_pictures: Vec<(usize, TextureId)>,
    /// The band under VRChat's tabs is up, and says what is pointed at.
    pub hint_band: bool,
    /// The camera tools' words are among the parts up (batch 1227 round 7): the OSC-off line is said there, and nowhere else ([`osc_line_in`]).
    pub camera_words_here: bool,
    /// The hole in the sheet what shows small is seen through, in the sheet's back's units.
    pub sheet_hole: Option<Rect>,
    /// What All tools' large tiles hold, for real: the newest 3D captures, the newest picture.
    pub hero_captures: Vec<TextureId>,
    /// The worlds those captures are of, in their order.
    pub hero_capture_names: Vec<String>,
    pub hero_picture: Option<TextureId>,
    /// What the 3D view says of what was asked of it, and whether captures show small.
    pub view_said: Option<(String, String)>,
    pub view_small: bool,
    /// What is being reconstructed: its share done (0 to 1), and how many wait after it.
    pub reconstructing: Option<f32>,
    pub waiting: usize,
    /// VRChat in desktop mode: no fast walk, no tracking, and a real keyboard.
    pub desktop: bool,
    /// The menus stand still in the room: what is typed has a keyboard of its own under the page, and the page draws none
    /// ([`crate::overlay::orbit::keyboard`]). On the hand that holds them the keys are the page's.
    pub keys_apart: bool,
    pub fast_walk: bool,
    /// What would make it the better way, when it is on and goes through the play space.
    pub fast_walk_lesser: Option<&'static str>,
    /// How far (metres) from their place Fast walk, switched off, leaves the person: its tile has the way back.
    pub walk_left: Option<u16>,
    /// N4N0 is on: Ask has someone to talk to.
    pub n4n0: bool,
    /// The person switched N4N0's assistant off (listening, answers): the switch on Ask N4N0's tiles.
    pub assistant_off: bool,
    /// What plays on the computer.
    pub music: Option<(String, bool)>,
    /// Its artist or application, under its title.
    pub music_by: String,
    /// Its picture, as a texture of the canvas being painted.
    pub art: Option<TextureId>,
    /// The avatar worn has no capture kit, as VRChat's parameters say: a 3D picture cannot be taken, and the buttons say so.
    pub no_kit: bool,
    /// A recording being started, or being stopped: its Stop says so, and a second press does nothing.
    pub rec_starting: bool,
    pub rec_stopping: bool,
    /// What the parts around VRChat's camera show.
    pub camera: CameraNow,
    /// "Share 3D capture" under the wing (REQUEST18 3), while a capture of this world is here and none is public.
    pub share_here: Option<share_here::ShareTile>,
    /// A 3D picture's timer, in seconds.
    pub timer: u32,
    /// A 3D picture's length (the Capture page's "Picture length"): on the camera's 3D tiles, where it changes too.
    pub length: orbiters_core::settings::Photo3dLength,
    /// How far the sheet's list is scrolled, in its page's units, and the layout the app's own gallery uses.
    pub gallery_scroll: f32,
    pub gallery_layout: orbiters_core::settings::GalleryLayout,
    /// The volume of the app playing (the computer's where apps have none of their own), and whether it is muted; where what plays is and how long it lasts; whether the app
    /// playing it lets others move in it.
    pub volume: Option<(u8, bool)>,
    /// The app playing makes no sound Windows' mixer knows of: its volume shows as not found, and nothing is set (never the computer's in its place).
    pub volume_unfound: bool,
    /// The app playing, by name ("Chrome"), for what its volume's buttons say.
    pub music_app: String,
    pub music_times: Option<(u32, u32)>,
    pub can_seek: bool,
    /// What the world's video player has.
    pub world_video: Option<String>,
    /// A capture shows in 3D around the person, asked from here.
    pub view_showing: bool,
    /// The 3D picture of this computer the 3D view shows or opens (its session folder): its tile shows it is the one (batch 1201 B).
    pub view_dir: Option<PathBuf>,
    /// The gallery's tile a laser is on, in a headset: its 3D picture's buttons show on it ([`tile_acts`]).
    pub gallery_pointed: Option<usize>,
    /// Which instance was last asked for and how that is going, on the button pressed. Which result's link was just copied.
    pub invite_chip: Option<(String, InviteChip)>,
    /// Only the person's own VRChat account can send the last Invite me (REQUEST20 4): Connect VRChat shows.
    pub invite_vrchat: bool,
    pub video_copied: Option<usize>,
    /// YouTube's results, and what was searched.
    pub videos: Vec<VideoTile>,
    pub videos_for: String,
    /// History's page (REQUEST19 2): the videos played in worlds, those in view.
    pub history: HistoryFacts,
    /// The avatar gun's picker, made only while it shows; and whether the worn avatar has the gun (All tools offers it then).
    pub avatar_gun: GunFacts,
    /// Social's window and the quick menu's row over Now playing (batch 1201 D).
    pub social: SocialFacts,
    pub can_avatar_gun: bool,
    /// Public Avatars' page ([`public_avatars_sheet`]).
    pub public_avatars: public_avatars_sheet::AvatarsFacts,
    /// Talking with N4N0: where it stands, the conversation (whether the person said it, what was said), what N4N0 says right now, and how to call it by name when that is on.
    pub talk: TalkNow,
    /// Listening by itself (it hears when the person starts and stops), or by the button (F24).
    pub talk_auto: bool,
    /// The words heard so far of the sentence being said, replaced as more come (F23): not yet in the conversation.
    pub talk_heard: Option<String>,
    /// The browser was opened to sign in, from this page.
    pub talk_signing_in: bool,
    pub talk_lines: Vec<(bool, String)>,
    /// What each line of `talk_lines` names that N4N0's tools gave with an id (batch 1129 I): cards under the answer.
    pub talk_refs: Vec<Vec<orbiters_n4n0::cited::Cited>>,
    /// The VRChat account on show (its cards' Profile and Wear go for it), and whether the 3D worlds sheet is here (Go there).
    pub talk_account: Option<String>,
    pub talk_worlds: bool,
    /// What N4N0 asks to do and waits for the person's yes for, in their language (REQUEST20 6).
    pub talk_question: Option<String>,
    /// Its number (what its Yes and No answer).
    pub talk_question_id: Option<u64>,
    /// The conversation shown (`N4n0Status::conversation`).
    pub talk_conversation: u64,
    /// The Orbiters identity's epoch the page shows (`N4n0Status::account_epoch`).
    pub talk_epoch: u64,
    /// The press N4N0 listens to (`VoiceStatus::press`).
    pub talk_press: Option<u64>,
    /// The last turn failed and can be sent again: its turn's number, its button's words, and whether it may be pressed.
    pub talk_retry: Option<(u64, String, bool)>,
    /// What can be said to N4N0 now, in its empty conversation ([`super::say`]).
    pub sayable: Vec<super::say::Say>,
    /// What N4N0 is doing now.
    pub talk_doing: Option<String>,
    /// The microphone N4N0 listens to, or heard nothing from, by its name; and while it hears nothing, another one that does
    /// (its id and name).
    pub talk_mic: String,
    pub talk_hears: Option<(String, String)>,
    /// What N4N0 did, newest first, and whether the page shows it rather than the conversation.
    pub talk_log: Vec<TalkLogRow>,
    pub talk_actions: bool,
    /// Tracking smoothing: on or off and each kind's milliseconds, and what the driver does now (`None`: not here).
    pub tracking: Option<(bool, [u16; 3], String)>,
    /// VR settings beside it.
    pub space: SpaceFacts,
    /// Why not, when it is not here.
    pub tracking_note: String,
    /// The smoothing slider held, and where.
    pub smoothing_held: Option<(Smoothed, u16)>,
    /// The FPS booster's sheet, made only while it shows.
    pub booster: BoosterFacts,
    /// Free space sheet (Quick clean & Move VRC pics), populated while it shows.
    pub free_space: FreeSpaceFacts,
    /// Total bytes Quick clean would free with the current choice (for the head button's hover caption).
    pub free_space_bytes: u64,
    /// Live translation, for its sheet.
    pub translate: TranslateFacts,
    pub n4n0_says: Option<String>,
    pub wake_word: Option<String>,
    /// The ring's cells can be picked by the number keys: on the desktop's wheel.
    pub digits: bool,
    /// Hide was pressed, and only the way back shows.
    pub hidden: bool,
    /// Enzo: the wheel's keys show only while Alt is held.
    pub key_caps: bool,
    /// The sheet is away for a moment.
    pub peek: bool,
    /// The wing or its strip lies beside the sheet: it has the name and what plays already.
    pub beside_wing: bool,
    /// The Quick Menu's parts are in a strip under it: its caption lies under that.
    pub strip_caption: bool,
    /// The wing lies on the Quick Menu's left (the right hand holds it, [`super::vr::quick_menu_places`]): Quit everything is at its caption's
    /// left end there, and the beta's row starts after it (Enzo 2026-12-15: "the stop all button is slipping with the beta elements").
    pub wing_on_the_left: bool,
    /// The page of microphones: each and how much it hears, whether they were listed yet, what a press chooses one for, and what is
    /// chosen (its id; none: it follows VRChat's, or Windows' default).
    pub mics: Vec<MicTile>,
    pub mics_read: bool,
    pub mic_use: MicUse,
    pub voice_on: bool,
    pub voice_mic: String,
    pub n4n0_mic: String,
    /// What the sheet of settings shows: as chosen, and the sound device for VR, by name.
    pub orbit: OrbitSettings,
    pub vr_output: Option<String>,
    /// The calibration check records now (its switch in Settings).
    pub calibration_check: bool,
    /// 3D picture timings are written (their switch in Settings).
    pub splat_timings: bool,
    /// The place the language picker is at.
    pub language_choice: Option<orbiters_i18n::Language>,
    /// What the Instances sheet lists, and what the last invite said.
    pub worlds_visited: Vec<WorldVisit>,
    /// The person's VRChat world favorite lists, in VRChat's order, for a star's list to choose from.
    pub favorite_lists: Vec<FavoriteList>,
    /// The row whose star's list is up.
    pub favorite_choosing: Option<usize>,
    pub invite_said: Option<String>,
    /// What the caption says with nothing pointed at (a key to hold).
    pub hint: Option<(&'static str, &'static str)>,
    /// A 3D picture is asked for and waits for this: said like a note, for as long as it waits.
    pub picture_wait: Option<orbiters_n4n0::status::PhotoWait>,
    /// What stopped a 3D picture: it goes before anything else the caption or the sheet's foot would say, for a few seconds.
    pub note: Option<(String, String)>,
    /// What is pointed at.
    pub pointed: Option<Action>,
    /// What the sheet shows, and the page's name.
    pub sheet: Option<Sheet>,
    pub sheet_title: String,
    /// The lit tab's pill on its way from the tab lit before, while it is.
    pub tab_slide: Option<TabSlide>,
    /// Calls can be made here, a state chosen, a light set.
    /// What plays has a link to copy, and it was copied where a card can be dropped.
    pub can_copy_playing: bool,
    pub can_drop_playing: bool,
    /// Why Drop link cannot put a card in the world, when it cannot (Enzo, VR feedback F3: greyed, saying why).
    pub drop_why: DropWhy,
    /// Whether "Play on hand player" can be pressed (greyed on an avatar known without N4N0, batch 1214).
    pub player_why: crate::hand_player::PlayerWhy,
    pub playing_link_copied: bool,
    pub can_call: bool,
    /// Calls are not open to this Orbiters account (N4N0 calls): Call stays on All tools, greyed out, "Coming soon".
    pub calls_soon: bool,
    pub can_states: bool,
    /// Locomotion system status shown in the footer of the overlay's Avatar state sheet (`(text, detected)`).
    pub states_locomotion: Option<(String, bool)>,
    /// Whether "Keep my pose" (`n4n0.carry_pose`) is on.
    pub keep_pose: bool,
    pub deleting_state: Option<String>,
    pub video_cacher: crate::parts::video_cacher::Status,
    pub can_light: bool,
    /// In VR, a close on the sheet and the wing.
    pub vr_close: bool,
    /// On a Mac's screen: nothing of a headset is offered, and no 3D picture is taken but with `mac_camera` ([`super::Panels::on_a_mac`]).
    pub mac: bool,
    /// In a Mac's headset, which has no play space to move and no picture of what is seen ([`super::Panels::in_a_macs_headset`]).
    pub mac_headset: bool,
    /// On a Mac: its engine gives VRChat's stream camera.
    pub mac_camera: bool,
}

impl Facts {
    /// The page typed in draws no keys of its own: a screen's has the computer's keyboard, one that stands in the room the headset's.
    pub fn no_page_keys(&self) -> bool {
        self.desktop || self.keys_apart
    }

    /// A Mac overlay must not offer a Play action the window will ignore.
    pub fn offers_hand_player(&self) -> bool {
        // (Nor is there a hand of an avatar's to play it on before VRChat has one.)
        self.before.is_none() && (!self.mac || crate::hand_player::SUPPORTED)
    }

    /// VRChat's stream camera cannot be read here: nothing takes a picture.
    pub fn no_camera(&self) -> bool {
        self.mac && !self.mac_camera
    }
}

/// A capture turning on a sheet.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct OpenedView {
    /// Its picture, once there is one; the plate it stands on, as a line over it (0 to 1).
    pub picture: Option<TextureId>,
    pub plate: Vec<[f32; 2]>,
    /// Why it cannot show.
    pub failed: Option<String>,
    /// It is a first picture, sharpening into the final one by itself (batch 1231).
    pub sharpening: bool,
    /// It is drawn straight to the screen, under the page: the page leaves its place clear (a Mac, batch 1222).
    pub straight: bool,
}

/// Result of the last manual Done in this camera session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineUpResult {
    Unchanged,
    Saved,
    ThisOpeningOnly,
    NotSavedOverLimit,
    NotSavedInvalid,
    NotSavedWriteFailed,
}

/// What a Done of a lining up says over the camera, for a few seconds (batch 1207): what became of the place, and what to do if it was not kept.
pub fn line_up_words(result: LineUpResult) -> (String, String) {
    let (title, body) = match result {
        LineUpResult::Unchanged => (tr("Nothing moved"), tr("The tools are where they were. Drag them onto VRChat's picture, then press Done.")),
        LineUpResult::Saved => (tr("Lined up"), tr("Kept for this avatar: the tools open here next time.")),
        LineUpResult::ThisOpeningOnly => (tr("Lined up for now"), tr("VRChat did not say where its camera opened, so this stays until the camera closes.")),
        LineUpResult::NotSavedOverLimit => (tr("Not saved: too far"), tr("That is farther than VRChat's camera ever opens, so the tools went back. Line them up again closer to its picture.")),
        LineUpResult::NotSavedInvalid => (tr("Not saved"), tr("This place could not be read, so the tools went back. Line them up again.")),
        LineUpResult::NotSavedWriteFailed => (tr("Not saved"), tr("Orbiters could not write it on this computer, so the tools went back. Line them up again.")),
    };
    (title.to_string(), body.to_string())
}

/// What the parts beside VRChat's camera show, besides its tiles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CameraNow {
    pub engine_video: bool,
    /// Where its panel is not seen yet: the parts show where it most likely is, say so, and settle on it once it is seen.
    pub finding: bool,
    /// The worn avatar's capture kit: there, missing, or not known yet (said as nothing: unknown is not missing).
    pub kit: Option<bool>,
    /// Putting on the public demo avatar, which has the kit: offered only where it can be done (signed in to VRChat through Orbiters).
    pub demo: Option<DemoSwitch>,
    /// Its own QR code scan.
    pub qr: CameraQr,
    /// Its Links button's read (batch 1215).
    pub links: CameraLinks,
    /// The QR code button reads the pictures taken too, beside the camera's stream (batch 1237); the picture the links shown come from.
    pub qr_by_pictures: bool,
    pub picture: Option<crate::controller::camera_tools::ScannedPicture>,
    /// The page a code opened, over the camera.
    pub web: Option<WebPage>,
    /// The tiles are on the camera's right: what they say lines up on that side.
    pub on_the_right: bool,
    /// Right after a 3D picture: its share buttons and how its shares go, and the friends' chooser (REQUEST13).
    pub share: Option<ShareView>,
    /// Lining the tools up with VRChat's camera by hand (batch 1129 J).
    pub line_up: LineUp,
    /// How the last Done of a lining up went: said over the camera for a few seconds ([`line_up_words`]).
    pub line_up_result: Option<LineUpResult>,
    /// Where the tools float in a headset (batch 1206): over the camera, or above a hand.
    pub tools_on: orbiters_core::settings::CameraToolsOn,
    /// The timer's "…" is open: Off and Record in its arc.
    pub more: bool,
    /// Reposition, where it can be done (in a headset, the eye's picture readable), and what it shows.
    pub reposition: Option<crate::overlay::orbit::camera_reposition::Shown>,
    /// A hand holds the tools by "Grab to drag".
    pub dragging: bool,
    /// Quick video recording state (.mp4) and elapsed seconds.
    pub video_session: u64,
    pub video_state: crate::state::VideoRecState,
    /// The video recording is a 1st person one, not VRChat's camera's.
    pub video_first_person: bool,
    pub video_seconds: u64,
    /// The microphone of the videos, before one and during it; None where there is nothing to turn ([`crate::state::VideoRecStatus::microphone`]).
    pub mic: Option<crate::state::VideoMic>,
    pub video_window_mode: bool,
    pub video_switched_stream: bool,
    pub video_audio_fallback: bool,
    /// Active framing guide over the camera viewfinder and whether video recording crops to it.
    pub framing: orbiters_core::video::FramingGuide,
    pub crop_to_guide: bool,
    /// Whether the framing guide picker is currently open.
    pub framing_open: bool,
    /// Camera picture's real aspect ratio (width / height); <= 0 falls back to 16:9.
    pub aspect: f32,
    /// OSC is off where the camera tools need it (batch 1227 D): said under them, and over VRChat's wheel, with how to turn it on.
    pub osc_off: Option<OscOff>,
    /// Nothing tells where VRChat's camera is: a 3D picture needs it moved a little first.
    pub place_unknown: bool,
}

pub use crate::osc_off::{osc_off_of, osc_off_short, osc_off_state, osc_off_words, OscOff};

/// Where the OSC-off line is said this frame (batch 1227 round 7), so that with several of N4N0's parts up it reads as one line and not as
/// several warnings: under the camera tools while they are drawn (where the need is); else in an open sheet's head; else in the Quick Menu's
/// wing or under the wheel. Only ever inside a part that is up: nothing appears by itself while no menu is open and no camera tools are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OscLineIn {
    Camera,
    Sheet,
    Caption,
}

pub fn osc_line_in(facts: &Facts) -> Option<OscLineIn> {
    facts.camera.osc_off?;
    Some(if facts.camera_words_here {
        OscLineIn::Camera
    } else if facts.sheet.is_some() {
        OscLineIn::Sheet
    } else {
        OscLineIn::Caption
    })
}

/// Lining the camera's tools up with VRChat's camera by hand: a small round button among the tools while they show (since 0.3.12-dev.2), under
/// way once asked for (that button, or Settings' power-user group). Never offered by itself (owner, 2026-12-19: normal use asks for no
/// calibration; batch 1227 D round 3 took away the full pill that appeared while where they are was a guess).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineUp {
    #[default]
    Hidden,
    Again,
    On,
}

impl CameraNow {
    /// The QR code button's scan reads the pictures taken too: a press of it takes one.
    pub fn qr_takes_a_picture(&self) -> bool {
        self.qr_by_pictures && self.qr != CameraQr::Off
    }

    /// The state of the 1st person video, or of VRChat's camera's: one records at a time.
    pub fn video_of(&self, first_person: bool) -> crate::state::VideoRecState {
        if self.video_first_person == first_person { self.video_state } else { crate::state::VideoRecState::Idle }
    }

    /// Why a press on one video's button starts nothing: the other video records.
    pub fn other_video(&self, first_person: bool) -> Option<&'static str> {
        (self.video_state != crate::state::VideoRecState::Idle && self.video_first_person != first_person).then(|| {
            if first_person { tr("VRChat's camera is recording a video. Stop it first.") } else { tr("A 1st person video is recording. Stop it first.") }
        })
    }

    /// A video records with the microphone in it.
    pub fn video_mic(&self) -> bool {
        self.video_state != crate::state::VideoRecState::Idle && self.mic == Some(crate::state::VideoMic::On)
    }

    pub(super) fn can_record(&self) -> bool {
        orbiters_core::here::HERE.video_recording || self.engine_video
    }
}

/// The demo avatar, asked for from beside the camera.
#[derive(Clone, Debug, PartialEq)]
pub enum DemoSwitch {
    Offered,
    Busy,
    Done,
    /// Why not.
    Failed(String),
}

/// What the camera's QR code tile is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CameraQr {
    #[default]
    Off,
    Looking,
    /// VRChat's camera sends no picture to read: how to make it.
    NoPicture(String),
    /// Looking, and a code is in view: part of it outside the camera's picture, off this side when known.
    Cut(Option<orbiters_n4n0::QrSide>),
    /// Looking, and a code is in view that could not be read yet.
    Unclear,
    /// Looking: a code was read that holds no web link.
    NotALink,
    /// Looking in the pictures the person takes.
    Pictures(crate::controller::camera_tools::ByPicture),
}

/// What the camera's Links button is doing (batch 1215).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CameraLinks {
    #[default]
    Off,
    /// The text reader downloading (the first time): how much of it is here, 0 to 1.
    Downloading(f32),
    Reading,
    /// The links read, to pick one.
    Found(Vec<orbiters_n4n0_core::links::ReadLink>),
    /// Read, no link: how many lines of text were.
    NoLink(u32),
    /// VRChat's camera sends no picture to read: how to make it.
    NoPicture(String),
    /// Why it could not read.
    Failed(String),
}

impl CameraLinks {
    /// It reads now (or gets its reader).
    pub fn busy(&self) -> bool {
        matches!(self, CameraLinks::Reading | CameraLinks::Downloading(_))
    }
}

/// A page opened from a code, as its bar and its view show it.
#[derive(Clone, Debug, PartialEq)]
pub struct WebPage {
    pub url: String,
    pub title: String,
    pub state: WebState,
    /// The page as drawn, once it is.
    pub picture: Option<TextureId>,
    /// The engine is still loading it (shown or not).
    pub busy: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WebState {
    Loading,
    /// No picture of it yet, long after it was opened (`camera_web::SLOW_AFTER`): said, with Try again.
    Slow,
    Shown,
    /// Why not.
    Failed(String),
}
