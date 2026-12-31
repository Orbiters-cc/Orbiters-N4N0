//! The Orbiters menu around VRChat's own menus: a second ring around the Action Menu's wheel and one wing docked to the Quick Menu, showing as they open and gone as they close, so that
//! world search, YouTube, previous instances, what plays and 3D pictures are right where the person already is (docs/orbit-overlays.md).
//!
//! The same parts are drawn for both modes: a borderless topmost window each in desktop mode ([`desktop`]), a SteamVR overlay each in VR ([`vr`]). What is common is here: [`Panels`] paints
//! them and does what they are pressed for; [`zones`] says where they go, [`panels`] what they hold, [`detect`] how a menu is known to be open on the desktop, [`block`] how the trigger
//! is taken from VRChat in VR.
//!
//! **Nothing here touches the game**: no injection, no reading of its memory, ordinary windows and overlays, its own window's picture through Windows Graphics Capture only while a menu is
//! showing or a key has just asked for one. Closed, nothing is painted, and no window or overlay shows.

pub mod before;
pub mod block;
pub mod camera_frames;
pub mod camera_share;
pub mod camera_reckon;
pub mod camera_reposition;
pub mod camera_session;
pub mod camera_track;
pub mod camera_web;
pub mod panel_spot;
pub mod tools_drag;
pub mod vrchat_grip;
pub mod detect;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod find_menu;
pub mod faces;
pub mod ground;
// (Everywhere: the picture set and the menus' tests draw its panels too. Nothing shows them over VRChat on Linux yet.)
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) mod desk_shared;
#[cfg(windows)]
pub(crate) mod dcomp;
#[cfg(windows)]
pub mod desktop;
#[cfg(target_os = "macos")]
pub mod desktop_mac;
#[cfg(windows)]
pub(crate) mod gpu_sheet;
#[cfg(windows)]
mod gpu_sheet_dxbc;
#[cfg(any(windows, target_os = "macos"))]
pub(crate) mod desk_mouse;
#[cfg(any(windows, target_os = "macos"))]
pub mod desk_translate;
#[cfg(windows)]
pub mod desk_notice;
pub mod desk_stop;
#[cfg(windows)]
mod desk_dev_press;
#[cfg(windows)]
pub mod paint_bench;
// The scroll bench is a developer's tool: built with `--features scroll-bench` (and in tests), never in the app people get.
#[cfg(all(windows, any(test, feature = "scroll-bench")))]
pub mod scroll_bench;
// Overlay RAM attribution harness (batch 1213): built only with `--features ram-study`, never in the app people get. It drives the shipped code; it
// switches nothing in it.
#[cfg(all(windows, feature = "ram-study"))]
pub mod ram_study;
pub mod pacing;
pub mod panels;
pub mod pose_timer;
pub mod qm_buttons;
mod page_painter;
pub mod retro;
pub mod sheet_view;
mod closing_page;
mod launcher;
pub mod arrange_tools;
mod widgets;
#[cfg(target_os = "macos")]
pub mod live_layer;
mod clip;
pub mod standalone;
pub mod vr;
pub mod zones;

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::menu_ui::{self, Skin, View};
use super::menu_retro;
use super::elastic::{self, Dropped, Moved, Scroller, Span, Surface, Took};
use super::list_scroll::{self, step as scroll_step};
pub use super::elastic::Scrolled;
use super::worlds::Worlds;
use super::Canvas;
use crate::backend::Ctl;
use crate::ipc::N4n0Command;
use crate::menu_host::MenuHost;
use crate::state::{CaptureState, Snapshot};
use egui::{pos2, vec2, ColorImage, Pos2, TextureHandle, TextureId, TextureOptions, Vec2};
use orbiters_core::settings::MenuLook;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_n4n0_core::menu::layout;
use orbiters_n4n0_core::menu::{Effect, Page, PlayingVolume, Target, TIMERS};
use panels::{Action, Facts, Item, Recent, Sheet};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use zones::{Around, Group, Placed, Zone};

/// What the Free space chip's amount is counted from ([`Panels::free_space_clean_key`]).
type FreeSpaceKey = (crate::parts::quick_clean::State, bool, u64, usize, Vec<u64>, bool);

fn free_space_key(status: &crate::parts::quick_clean::Status, kept: usize) -> FreeSpaceKey {
    (status.state, status.cleaned, status.cache_plan, kept, status.rows.iter().map(|r| r.bytes).collect(), status.vrchat_running)
}

/// How long a tile pressed once waits for the second press that confirms it (Clean VRChat cache, Quit everything).
pub(crate) const ARM_FOR: Duration = Duration::from_secs(6);
/// How many screens the way back keeps: older ones go first.
const TRAIL_MOST: usize = 64;
/// How many people's faces stay in memory while the menus rest: more than any page shows at once.
const FACES_AT_REST: usize = 24;
/// A second press of Fast walk's tile this soon after one is the same press counted twice, never a change of mind.
const FAST_WALK_AGAIN: Duration = Duration::from_millis(600);

/// Fixed navigation belongs to the displayed row, not every unrelated field in the menu.
/// Indexed actions retain whole-menu validation so replacement data cannot inherit a press.
fn menu_press_compatible(shown: &orbiters_n4n0_core::menu::Menu, live: &orbiters_n4n0_core::menu::Menu, element: usize) -> bool {
    let page = layout::shown(shown);
    let Some(row) = page.elements.get(element) else { return false; };
    if matches!(row.target, Target::Key(_) | Target::Space | Target::Backspace) {
        return shown.page == live.page && shown.layout == live.layout && shown.typing == live.typing && shown.friend_field() == live.friend_field()
            && shown.subject == live.subject && shown.feedback.subjects.get(shown.subject) == live.feedback.subjects.get(live.subject)
            && shown.sharing == live.sharing;
    }
    if !matches!(row.target, Target::Close | Target::Back | Target::YouTube | Target::Call | Target::Photo | Target::Music
        | Target::Light | Target::States | Target::Tracking | Target::Suggest | Target::More | Target::Instances | Target::History | Target::Microphones) {
        return shown == live;
    }
    if shown.page != live.page || shown.open != live.open || !live.open || shown.pages != live.pages
        || shown.back_on_the_sheet != live.back_on_the_sheet { return false; }
    // Back has a contextual destination on the keyboard and sharing pages.
    if row.target == Target::Back && ((shown.page == Page::Type && shown.typing != live.typing)
        || (matches!(shown.page, Page::ShareTo | Page::Explicit) && shown.share_from != live.share_from)) { return false; }
    let current = layout::shown(live);
    current.elements.get(element) == Some(row) && layout::state(shown, row).pointable()
        && layout::state(shown, row) == layout::state(live, row)
}

/// Whether a press acts when let go rather than when pressed: the share buttons and the friends' chooser (REQUEST13),
/// so that a part going away under a held trigger cancels it.
fn commits_on_release(action: Action) -> bool {
    matches!(
        action,
        Action::ShareTo(_) | Action::SharePublic(_) | Action::ShareConfirm(_) | Action::ShareCancelConfirm | Action::ShareDismiss(_) | Action::ShareWaitCancel(..)
            | Action::ShareHere(_) | Action::ShareHereYes(_) | Action::ShareHereNo | Action::ShareHereClose(_)
            | Action::ChooserPerson(_) | Action::ChooserPage(_) | Action::ChooserSend(_) | Action::ChooserClose | Action::ChooserRetry
            | Action::CameraLinkOpen(_)
    )
}

/// A press's name for the usage statistics: the action's own (`Capture(3)` is `Capture`, `Page(Key('a'))` is `Page.Key`).
fn usage_name(action: &Action) -> String {
    crate::usage::stable_name(&format!("{action:?}"))
}

// (Below the overlay since batch 1214, for the recorder's start: `layers`.)
pub use crate::panels_wanted::{desk_translate_reads, desktop_badge_wanted, wanted_on_desktop};

/// Whether the desktop's panels answer the service's request for N4N0's menu (All tools beside VRChat's menu, [`Panels::serve_menu`]): in
/// VRChat's desktop mode; in VR the one before the person does ([`super::menu::serves_menu_request`]).
pub fn desktop_serves_menu_request(snap: &Snapshot) -> bool {
    snap.n4n0.desktop_mode
}


mod panel;
pub use panel::{Appear, Bloom, Morph, Panel, Pressed};
use panel::*;
mod recents;
use recents::*;
mod sheets;
mod sync;
mod actions;
mod erase;
pub mod keyboard;
mod problem;
mod typing;
mod paint;

/// What the sheet's page is drawn on: its canvas, and what draws there, as their textures are that canvas's own. Made anew when the window's size changes the canvas's.
struct Stage {
    canvas: Canvas,
    host: MenuHost,
    worlds: Option<Worlds>,
    px: [u32; 2],
    retro: bool,
    /// What N4N0's pages on the sheet are drawn with: the accent chosen for these menus.
    skin: Skin,
    /// (the accent, the language, the window's look as [`orbiters_ui::theme::generation`] counts it)
    skin_for: ([u8; 3], orbiters_i18n::Language, u32),
    painter: page_painter::Painter,
    epoch: u64,
    cache: Vec<page_painter::Frame>,
    retired: Vec<page_painter::Frame>,
    sheet_picture: Option<page_painter::CompleteSheet>,
    restore: bool,
    /// The snapshot actually shown, including the head and the capture hole.
    presented: Option<(u64, std::sync::Arc<Facts>, f64)>,
    presented_facts_gen: u64,
    presented_scene: Option<page_painter::Scene>,
    navigation: Option<String>,
    /// The sheet still shows the page left while the next one's first picture is painted (Enzo, 2026-11-13: "when switching from page to page, there is 1 or a few
    /// frame where no page is visible"): seen, but nothing on it is pointable, as its targets are the old page's.
    stale: bool,
    async_pages: bool,
    remote_pictures: crate::worlds::Pictures,
    worker_phases: super::PaintPhases,
}

/// N4N0's pages inside a sheet are drawn here, so what is chosen reaches them with nothing to update on the avatar's screen, which is another drawing altogether. Where a page has a colour of its own (a tile's tint, a danger's red), that stays.
pub(crate) fn page_skin(accent: [u8; 3]) -> Skin {
    let standard = Skin::current();
    let mut colors = orbiters_n4n0_core::menu::theme::Theme::MODERN.colors;
    colors.accent = accent;
    // The window's look (Settings, Appearance), as every other page of a sheet has it: the sheets' ground for its card, a tile's depth for
    // its tiles and fields, the window's text. The steps between them follow, as a theme's own do.
    let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
    (colors.background, colors.surface, colors.text, colors.muted) = (rgb(panels::look::opaque()), rgb(panels::look::tile()), rgb(orbiters_ui::theme::fg()), rgb(orbiters_ui::theme::fg_3()));
    Skin { palette: menu_ui::Palette::new(&colors), retro: standard.retro.clone(), strings: standard.strings.clone() }
}

#[cfg(test)]
mod page_skin_tests {
    use super::*;

    /// The accent reaches what N4N0's pages draw with; its retro colours and its words stay as they are.
    #[test]
    fn an_accent_reaches_the_pages_in_a_sheet() {
        let pink = page_skin([255, 90, 170]);
        assert_eq!(pink.palette.accent, egui::Color32::from_rgb(255, 90, 170));
        let standard = Skin::english();
        assert_eq!(pink.retro, standard.retro);
        // In a sheet the page has the sheets' ground and the window's inks, where the avatar's screen keeps its theme's.
        assert_eq!((pink.palette.card, pink.palette.surface, pink.palette.text), (panels::look::opaque(), panels::look::tile(), orbiters_ui::theme::fg()));
        assert_eq!(page_skin(DEFAULT_PAGE_ACCENT).palette.accent, standard.palette.accent, "as it was until one is chosen");
        let french = orbiters_i18n::in_language(orbiters_i18n::Language::Fr, || page_skin([1, 2, 3]));
        assert_eq!(french.strings.language(), "fr", "N4N0's pages speak the language chosen");
    }
}

const DEFAULT_PAGE_ACCENT: [u8; 3] = orbiters_n4n0_core::menu::theme::Theme::MODERN.colors.accent;

impl Stage {
    fn new(px: [u32; 2], with_worlds: bool, media: &std::sync::Arc<crate::media::Watcher>) -> Self {
        let canvas = Canvas::zoomed(px[0], px[1], px[0] as f32 / layout::WIDTH as f32).in_orbit_look();
        let host = MenuHost::with_media(canvas.ctx().clone(), media.clone()).holding(orbiters_n4n0::MenuHolder::Panels);
        let worlds = with_worlds.then(|| Worlds::alone(canvas.ctx().clone()));
        Self { remote_pictures: crate::worlds::Pictures::new(&canvas.ctx()).within(super::PICTURES_HOLD), async_pages: false, worker_phases: Default::default(), painter: page_painter::Painter::with_context(px, canvas.ctx().clone()), epoch: 0, cache: Vec::new(), retired: Vec::new(), sheet_picture: None, restore: false, presented: None, presented_facts_gen: 0, presented_scene: None, navigation: None, stale: false, canvas, host, worlds, px, retro: false, skin: page_skin(DEFAULT_PAGE_ACCENT), skin_for: (DEFAULT_PAGE_ACCENT, orbiters_i18n::language(), u32::MAX) }
    }
}

/// How long a card asked of the avatar may take to come out before that is said ([`Panels::follow_drop`]).
const DROP_WAIT: Duration = Duration::from_secs(4);

/// A Drop in world followed to its outcome ([`Panels::follow_drop`]).
#[derive(Clone, Debug)]
struct DropSent {
    link: String,
    at: Instant,
    /// The card out when it was asked for (`CardView::serial`, 0 for none): only a later one is this drop's (CT5: a second Drop of the same link
    /// was confirmed at once by the first one's card, even refused).
    after: u32,
}
/// The caption's title for why Drop in world could not drop.
const DROP_TITLE: &str = mark("Drop in world");

/// What is hidden around each of VRChat's menus ([`Panels::hidden_for`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HiddenMenus {
    quick_menu: bool,
    wheel: bool,
}

/// The parts of whichever menu is open, and what they do. The platform says what is open, where the pointer is and when it presses; it takes the pictures.
pub struct Panels {
    backend: Ctl,
    /// Play on hand player in a headset (batch 1214): the video the VR overlay plays next, and a close asked of it.
    pub(crate) hand_asked: Option<(String, String)>,
    pub(crate) hand_close_asked: bool,
    /// Pressed on our own menus before VRChat has any, for whoever has the avatar worn.
    pub(crate) before_picked: Vec<before::Pick>,
    /// The egui passes its parts and pages took (here or on the page worker), for the performance record and the idle tests.
    pub drawn: Drawn,
    /// What reads the computer's music for the menu on the sheet: this process's own ([`crate::media::watcher`]), but in a test, which says what plays.
    media: std::sync::Arc<crate::media::Watcher>,
    stage: Stage,
    list: Vec<Panel>,
    /// What stopped a 3D picture, said for a moment.
    note: PictureNote,
    /// When a video was last asked for here, and the last refusal seen (`Snapshot::video_refused`).
    video_asked: Option<Instant>,
    video_refused_seen: Option<u32>,
    /// A 3D picture is being taken: its end is said.
    was_flying: bool,
    /// How far the person went during a 3D picture's flight (in a headset, `vr.rs` tells it the tracked poses): said at its end.
    pub stillness: pose_timer::Stillness,
    /// Where the gallery is going to, as its wheel said.
    gallery_to: f32,
    /// What was last asked for YouTube's results' pictures, and how many there were.
    videos_asked: Option<std::ops::Range<usize>>,
    videos_had: usize,
    /// How many lines the conversation had.
    talk_had: usize,
    /// How far down its foot was then.
    talk_foot: f32,
    /// The place held along what plays; where it was let go; where it was moved to, and when.
    seeking: Option<f32>,
    /// The sound devices to choose from on the sheet of settings, and those on their way.
    audio_outputs: Vec<orbiters_core::settings::AudioEndpoint>,
    audio_outputs_coming: Option<mpsc::Receiver<Vec<orbiters_core::settings::AudioEndpoint>>>,
    /// What was last taken as how the parts look.
    style_seen: Option<(orbiters_core::settings::OrbitSettings, Option<String>, Option<orbiters_i18n::Language>, orbiters_i18n::Language, (u32, u32), u64)>,
    /// A capture turning on the sheet, on the desktop: its view, its newest picture not painted yet, what it has been painted with, and the hand on it.
    clip: Option<clip::Playback>,
    sheet_view: Option<sheet_view::SheetView>,
    view_frame: Option<sheet_view::Frame>,
    /// How it is getting on, and whether it still sharpens, as last seen.
    view_state: Option<(sheet_view::ViewState, bool)>,
    /// It is drawn straight to the screen where the system has a way (a Mac's own loop says so: [`Panels::draws_straight`]).
    straight: bool,
    /// A capture to open on the gallery as soon as the list has it, and since when ([`Panels::show_capture`]).
    to_show: Option<(PathBuf, Instant)>,
    view_texture: Option<TextureHandle>,
    /// The closing effects' page, while it is open.
    closing_page: Option<closing_page::ClosingPage>,
    /// Home as our own Quick Menu's first page, kept a while after it closed.
    launcher: Option<launcher::LauncherPage>,
    view_plate: Vec<[f32; 2]>,
    turning: Option<Pos2>,
    /// A colour being chosen along the bar: seen at once, saved when let go, and when it last showed.
    hue_held: Option<([u8; 3], Instant)>,
    /// A 3D picture length chosen on the camera's tiles, and when: shown and used until the settings have it.
    length_held: Option<(orbiters_core::settings::Photo3dLength, Instant)>,
    /// The assistant switched on Ask N4N0's corner, and when: shown at once, until the settings say the same.
    assistant_held: Option<(bool, Instant)>,
    /// "Keep my pose" switched on Avatar state, until the settings say the same.
    keep_pose_held: Option<(bool, Instant)>,
    /// A smoothing slider held, where it is seen; saved when let go.
    smoothing_held: Option<(panels::Smoothed, u16)>,
    /// The FPS booster's sheet: its Details page, its one question, and the stop a press is held on.
    booster_details: bool,
    /// VR settings' sheet shows its smoothing sliders.
    space_page: panels::SpacePage,
    booster_asking: bool,
    booster_held: Option<orbiters_booster::Level>,
    /// The wheel's keys show.
    key_caps: bool,
    /// The sheet and all with it are away for a moment.
    peek: bool,
    /// A view is held out of the menu's (in a headset): it stays when the menu closes.
    pub view_taken: bool,
    /// The sheet left with such a view out: what the Quick Menu opens on when it comes back.
    resume: Option<(Sheet, String, f32)>,
    seek_late: Option<f32>,
    seek_asked: Option<(u32, Instant)>,
    /// The volume's level held (grabbed and dragged as the timeline is): where it is shown while held, the last level asked and when, and
    /// the level to ask at the next turn.
    volume_held: Option<u8>,
    volume_sent: Option<(u8, Instant)>,
    volume_late: Option<u8>,
    /// Captures of this computer's gallery asked to show in 3D, for the view that shows them.
    local_asked: Vec<super::worlds::Relayed>,
    /// Lists give at their ends and come back: not with Reduce motion.
    elastic: bool,
    /// How fast the list was thrown, in its units a second.
    throw: f32,
    /// What the wheel run into an end gives the list once it has glided there ([`list_scroll::glide`]).
    wheel_bounce: f32,
    /// What a trackpad does to the sheet's list ([`Panels::scroll_precise`], [`elastic::Scroller`]: the same as Worlds' own list's), and the sheet it is on. Each scroll
    /// is told in numbers to `vr-test.log`, where a person's own hands are to be read, when a Mac's overlay asks for it.
    scroller: Scroller,
    trackpad_sheet: Option<Sheet>,
    trace_scrolls: bool,
    /// The invite asked for last, and when; the result whose link was copied, and when.
    invited: Option<(String, Instant)>,
    /// All tools' Clean VRChat cache or Quit everything pressed once, and when: a second press within [`ARM_FOR`] does it (batch 1201 C).
    armed: Option<(Action, Instant)>,
    /// What the update button's second press asked of the service, shown until it answers.
    update_asked: Option<crate::update_pending::PendingUpdate>,
    quit_selection: crate::parts::quit_all::Selection,
    deleting_state: Option<(String, String, Instant)>,
    /// The last press of Fast walk's tile ([`FAST_WALK_AGAIN`]).
    fast_walk_pressed: Option<Instant>,
    /// The measure Clean VRChat cache's first press confirmed: the second cleans exactly that (review 2, C01).
    copied: Option<(usize, Instant)>,
    /// YouTube's History (REQUEST19 2): the window's Videos tab's store, read while its page shows; the row whose link was
    /// copied, and when; the rows whose pictures were asked for last.
    pub(super) history: panels::history_sheet::Store,
    history_copied: Option<(usize, Instant)>,
    history_asked: Option<Vec<String>>,
    /// The avatar gun's picker (`crate::avatar_gun_picker`): its lists, read while its page shows; the avatar pressed here
    /// and when (ringed until the settings say it back); the pictures of its avatars; the `AvatarGun/Choose` press seen
    /// last, and one waiting for the panels to come up.
    gun_store: crate::avatar_gun_picker::Store,
    /// Social's window and the quick menu's row (batch 1201 D): the conversation open, the list's page, a send under way.
    social: panels::SocialState,
    /// Friends' faces for Social's surfaces (batch 1202), read on threads of their own, with the session of this scope.
    faces: Option<faces::Faces>,
    face_scope: Option<crate::controller::vrchat_data::Scope>,
    /// The computer's keys and N4N0's dictations last taken for Social's field; the conversation shown from its newest at the next
    /// turn; how far it went at the last turn (what keeps it at its newest as lines come); the Pictures sheet opened to pick a picture
    /// for the message.
    social_keys_seen: Option<u32>,
    social_dictation_seen: Option<u32>,
    social_to_end: bool,
    social_talk_max: f32,
    social_picking: bool,
    /// The service was told N4N0's conversation (the old Ask page) is open.
    ask_open: bool,
    /// The person asked to talk to N4N0 (its Talk, N4N0 chosen among Social's conversations): the Ask page that opens for it
    /// listens by itself. Social opening where N4N0's conversation already was does not (batch 1228 N3).
    ask_asked: bool,
    /// When the service was last asked whether Orbiters takes reports (at most once a minute while Social shows), and the picture
    /// joined to the message as its chip shows it.
    reports_asked: Option<Instant>,
    social_thumb: Option<(String, std::sync::Arc<ColorImage>)>,
    gun_picked: Option<(String, Instant)>,
    gun_pictures: Option<crate::worlds::Pictures>,
    gun_choose_seen: Option<u64>,
    gun_choose_wait: Option<(u64, Instant)>,
    /// Public Avatars (`crate::public_avatars`): its lists, read while its page shows; the pictures of its avatars; its
    /// Public Avatars: the gallery's lists, their pictures, whether the search field has focus, its caret, and the last
    /// physical key seen for it.
    avatars: crate::public_avatars::Gallery,
    avatar_pictures: Option<crate::worlds::Pictures>,
    /// An arranged All tools: what its widgets show, and the pictures of the worlds and avatars on them (batch 1314).
    widgets: widgets::Widgets,
    widget_pictures: Option<crate::worlds::Pictures>,
    avatars_typing: bool,
    /// "Report a problem" as it is being written.
    problem: problem::Draft,
    avatar_favorites_asked: Option<(String, Instant)>,
    avatar_favorite_page: Option<(String, usize)>,
    avatar_favorite_said: u64,
    avatars_cursor: orbiters_n4n0_core::menu::FieldCursor,
    avatars_keys_seen: Option<u32>,
    /// A press on a list, which may yet be a drag; where the pointer is on the sheet; and what it turned out to press.
    drag: Option<Drag>,
    sheet_pointer: Option<Pos2>,
    header_pointer: Option<Pos2>,
    pressed_late: Option<Action>,
    pressed_facts: Option<std::sync::Arc<Facts>>,
    /// Actions let-goes earned before an earlier one ran, oldest first, each with the facts it was pressed on (verify2: a second
    /// release, or a second press, before the turn that runs it replaced the first).
    earned: std::collections::VecDeque<(Action, Option<std::sync::Arc<Facts>>)>,
    /// Last `(first, last, loaded.len())` gallery window asked/retained in `follow()` so pure scroll ticks
    /// within the same visible tile span skip rebuilding the 72-entry path `HashSet`.
    pictures_window: Option<(usize, usize, usize)>,
    /// The page whose pictures the large panel holds: another one coming up lets go of them, once.
    pictures_sheet: Option<Sheet>,
    /// Incremented whenever non-scroll fields of `self.facts` change, allowing `tessellate_takeover_gpu`
    /// to recycle its `Arc<Facts>` in place on pure scroll frames without cloning `Facts`.
    facts_gen: u64,
    /// Last `(sheet, scroll_bits)` tessellated for GPU presentation; when scroll advances on the same sheet,
    /// `GpuSheetRenderer` skips full-vertex `frame_signature` hashing.
    last_gpu_scroll: Option<(Sheet, u64)>,
    /// Bumped whenever `faces` arrives or `face_scope` changes so pure scroll ticks on `Social` can reuse `social.pictures`.
    faces_gen: u64,
    /// `faces_gen` last applied to `Takeover` on `Sheet::Social`.
    social_faces_gen: u64,
    /// Last `(videos_ptr, range_start, range_end)` asked for video history thumbnails.
    history_asked_key: Option<(usize, usize, usize)>,
    /// Cached `recent_words` for `Sheet::Pictures` keyed by `(first, last, count, now_minute, shown_len, lang)`
    /// when no reconstruction is running, avoiding 16 date/i18n allocations on every scroll frame.
    recent_words_cache: Option<(usize, usize, usize, u64, usize, orbiters_i18n::Language, std::sync::Arc<Vec<(usize, String, Option<f32>)>>)>,
    /// Where the person is, as last told to the usage statistics: which menu is up, the sheet on it, N4N0's page on that.
    usage_here: Option<(Option<Around>, Option<Sheet>, Option<Page>)>,
    /// Each screen as it was left: by its sheet and its name. N4N0's pages keep their results in the menu itself, which goes on being there, and the page they were on here.
    kept: HashMap<(Sheet, String), Kept>,
    kept_pages: HashMap<String, Page>,
    /// The way back: what opened the screens before this one, and what opened this one; where N4N0's page opened, under which its own pages lie.
    trail: Vec<Action>,
    page_root: Option<Page>,
    going_back: bool,
    /// The press that ran put the way back right itself (Back, a picture picked for Social): [`Panels::note_the_way`] adds nothing for it.
    navigated: bool,
    worlds_opened: bool,
    /// The stick's up and down on a page that turns by whole pages: when it last did.
    stick_paged: Option<Instant>,
    /// The page of microphones: what reads them while it shows, and the one asked to be Windows' default until Windows says so.
    mic_meters: Option<crate::audio_devices::Meters>,
    mic_asked: Option<String>,
    /// N4N0 hears nothing from its microphone: since when, how often each other one was heard, and the one offered
    /// ([`Self::follow_unheard`]).
    unheard_since: Option<Instant>,
    sound_on: std::collections::HashMap<String, u32>,
    talk_hears: Option<(String, String)>,
    /// The Instances sheet's worlds' pictures so far.
    visit_pictures: HashMap<String, egui::TextureId>,
    /// The last outcome of a world's star already said (batch 1129 D): a newer one is said on the Instances sheet.
    favorite_said: Option<u64>,
    /// The world whose star's list is up on the Instances sheet (batch 1206), by its id: it stays on that world as the rows come and go.
    favorite_choice: Option<String>,
    /// The VRChat account whose lists it chooses from.
    favorite_account: String,
    /// The tab that was lit when the sheet was last painted: when another is, with the sheet still up, the pill slides there ([`panels::TabSlide`]).
    tab_seen: Option<Action>,
    /// The parts are a screen's windows, each handed to it whole whatever part of it changed ([`Panels::in_windows`]): the lit tab's pill does not slide there,
    /// a tab switch is one paint of the head.
    tab_cut: bool,
    /// The middle of what the press under way is on, where the parts are placed: a sheet it opens comes out of it ([`Morph`]). Only during that press.
    pressed_at: Option<Pos2>,
    /// The worlds' own pictures, for the gallery's recordings that kept none (round 10's judges: half a screen of empty cards).
    gallery_world_pictures: HashMap<String, egui::TextureId>,
    /// The parts of menus that closed, one for a zone at most ([`Panels::rest`]).
    rested: Vec<Rested>,
    /// Shared lightweight egui context + font atlas for small shell parts (`Wing*`, `Wheel*`, `Camera*`, etc.),
    /// created lazily on first shell panel and dropped when menus stay closed.
    shell_ctx: Option<super::SharedCtx>,
    /// A part kept from an earlier opening has its interface made anew, fonts' atlas and all ([`Panel::renew`]). Off: it keeps them, which is most of what makes an opening
    /// quick. Kept, a letter can lie elsewhere in the part's atlas than in a new part's (the part drew other words before), and the edge of such a letter then comes out a
    /// level or two of 255 lighter or darker on some pixels; the sheet's page, whose interface was always kept, has always been so. On: every pixel as a new part's, and an
    /// opening saves only its buffers and its shapes. The report of the architecture review's `overlay-paint` stream has both measured.
    pub fonts_anew: bool,
    /// The page on the sheet (its back is in `list`).
    pub takeover: Option<Panel>,
    open: Option<Around>,
    recents: Recents,
    /// What tells the gallery a picture or video was just saved (batch 1213).
    media_news: MediaNews,
    /// The folders asked to be watched for it, by the settings they come from (VRChat's own settings are read once for them).
    media_watched: Option<(Vec<PathBuf>, Option<PathBuf>)>,
    /// The folders the gallery follows ([`crate::worlds::watch_media`]): only their notices make it look again.
    media_folders: Vec<PathBuf>,
    pub facts: Facts,
    /// Pixels of picture a placed pixel.
    sharp: f32,
    /// On a Mac's screen ([`Panels::on_a_mac`]).
    mac: bool,
    /// In a Mac's headset ([`Panels::in_a_macs_headset`]).
    mac_headset: bool,
    /// World search is the platform's in VR (where its 3D view lives), here on the desktop.
    worlds_here: bool,
    /// In a headset: the menu stands before the person by itself ([`standalone`]), for the service to know that it is up.
    pub(super) stands_alone: bool,
    /// The capture shown "Small here", lying in its world's page (batch 1213): when that page goes (back to the list, another world, another page, the menu
    /// closed) it goes too, instead of standing on where the page was, behind the menu.
    small_here: Option<u64>,
    /// "Small here" asked from its world's page, the view not yet showing that it took it (CT4): from the request on, not only once docked.
    small_here_asked: Option<Instant>,
    /// A link card asked of the avatar's N4N0 (Drop in world), and when: its outcome is said in the caption, whatever it is (batch 1213).
    drop_sent: Option<DropSent>,
    /// The person's Hide: nothing shows for this opening. What is hidden around the menu open ([`Panels::hidden_for`]).
    hidden: bool,
    /// Hidden around each of VRChat's menus, on its own (batch 1213, Enzo: "Make the 'Hide tiles' of the radial wheel separated to the 'Hide tiles' of the quick
    /// menu"): the Quick Menu's (and the camera's, which open with it), and the wheel's. Each is saved: `orbit.hidden` and `orbit.hidden_wheel`.
    hidden_menus: HiddenMenus,
    /// Talk is held.
    talking: bool,
    /// The press this page holds, by its stamp's number.
    ask_press: Option<u64>,
    /// The question said to N4N0 as shown on the Ask page (and whose).
    asked_shown: Option<(u64, u64)>,
    started: Instant,
    /// The time its pictures are painted at, when not the clock's: the headless bench's ([`paint_bench`]), whose turns must paint the same from one run to the next.
    clock: Option<f64>,
    /// The time its turns are taken at, when not the clock's: a test's own clock, a turn a fixed step on, so that what waits on time in a turn (a gesture whose end
    /// never came, a list's spring home, the speed a list is thrown at) waits the same whatever else the machine is doing.
    turn_at: Option<Instant>,
    bloom: Bloom,
    /// Where the sheet's back and its page go.
    pub back_place: Option<Placed>,
    pub hint_place: Option<Placed>,
    pub takeover_place: Option<Placed>,
    /// Whether the search/typing field on `Sheet::Menu` has focus (Escape leaves it first; in a headset, the keyboard is up for it).
    menu_typing: bool,
    /// The page of N4N0's menu that was typed in last turn, in a headset: another, however it came, is typed in from the start.
    menu_typed: Option<orbiters_n4n0_core::menu::Page>,
    /// What the service was last told of the sheet (open, dictation, keyboard, called up by the person).
    reported: Option<(bool, bool, bool, bool)>,
    /// The service's last request for N4N0's menu (`N4n0Status::menu_request`) seen here, and whether All tools (or a page of the menu
    /// on the sheet) shows because of one: on the desktop it is N4N0's menu when the avatar's screen does not take it ([`Panels::serve_menu`]).
    request_seen: Option<u32>,
    serving: bool,
    /// The assistant's last page request opened here (`N4n0Status::assistant`'s `open`), and one waiting for these
    /// panels to be up, since when (REQUEST20 6).
    assistant_seen: Option<u32>,
    assistant_wait: Option<(u32, Instant)>,
    /// What plays's picture as last made, by its name: panels make their own textures of it.
    art: Option<(String, std::sync::Arc<ColorImage>)>,
    /// The camera's tiles lie on its right ([`super::vr`]): what they say lines up on that side.
    pub camera_right: bool,
    /// When Stop was pressed: it says Stopping at once, and another press does nothing.
    stop_asked: Option<Instant>,
    /// Where the camera's panel is not seen yet: its tools show where it most likely is ([`super::vr`]).
    pub camera_finding: bool,
    /// Lining the camera's tools up with VRChat's camera by hand, and whether Done was pressed since [`Panels::take_line_up_done`] (batch 1129 J).
    camera_line_up: panels::LineUp,
    line_up_result: Option<panels::LineUpResult>,
    line_up_done: bool,
    line_up_reset: bool,
    /// The headset's camera cluster (batch 1206): the timer's "…" open; where the tools float, as just chosen here until the settings say it
    /// back.
    camera_more: bool,
    camera_framing_open: bool,
    video_last_shown: Option<(u64, Instant)>,
    camera_tools_held: Option<(orbiters_core::settings::CameraToolsOn, Instant)>,
    /// Reposition, where it can be done, what it shows ([`super::vr`] says), and whether it was pressed since [`Panels::take_reposition`].
    camera_reposition: Option<camera_reposition::Shown>,
    camera_dragging: bool,
    reposition_asked: bool,
    dismiss_camera: bool,
    /// The page a code found beside the camera opened over it, and which of the camera's scans found it.
    web: Option<camera_web::CameraWeb>,
    /// The share buttons after a 3D picture: the first time's question, the friends' chooser (REQUEST13).
    share: camera_share::CameraShare,
    /// A share button pressed: it acts when let go on it, never when its part went away under the trigger.
    share_held: Option<Action>,
    /// Backspace held on the page's keyboard (batch 1233, [`erase`]).
    backspace_held: Option<orbiters_n4n0_core::menu::erase::HeldBackspace>,
    /// The menus stand still in the room, on no hand ([`Self::set_stands`]).
    stands: bool,
    /// "Share 3D capture" (REQUEST18 3): the first time's question up on its tile, for the capture it names; that capture's
    /// thumbnail (its folder, and the picture once read), and the read under way.
    share_asking: Option<u64>,
    share_thumb: Option<(String, Option<std::sync::Arc<ColorImage>>)>,
    share_thumb_coming: Option<mpsc::Receiver<(String, Option<ColorImage>)>>,
    web_for: Option<u64>,
    /// That page was opened from a code's mark in the headset's view, not by the camera's scan; and when a laser was last on such a mark, until its
    /// page's engine is no longer kept ready ([`Panels::page_ahead`]).
    web_from_view: bool,
    web_ahead: Option<Instant>,
    /// An engine started ahead while the camera looks for a code, and when one was last started (Request 18: a code's page opens without the engine's
    /// start, which took 9 to 30 s in Enzo's headset session).
    web_spare: Option<camera_web::Spare>,
    web_spare_at: Option<Instant>,
    /// The last pictures of pages closed lately, by the link their code held: the same code read again shows its page at once.
    web_remembered: Vec<(String, std::sync::Arc<egui::ColorImage>, Instant)>,
    /// Parts kept from menus that closed were let go of since the paint worker was told which there are ([`Panels::parts_went`]).
    some_went: bool,
    /// When the demo avatar was put on: said for a moment.
    demo_done: Option<Instant>,
    /// The links the desktop sent to the browser, in tests.
    #[cfg(test)]
    pub opened_in_browser: Vec<String>,
    /// Last persisted `orbit.hidden` and `orbit.hidden_wheel` seen in `Snapshot`, to sync on startup/reload without clobbering local toggles.
    hidden_from_snap: Option<HiddenMenus>,
    /// Desktop window client size when placing `Zone::SheetPeek` on screen (`None` in VR).
    peek_client: Option<egui::Vec2>,
    /// VRChat's Quick Menu's and its wheel's centre and unit in that window, where they were found (`find_menu`); their usual ones without.
    peek_menus: Option<[(egui::Pos2, f32); 2]>,
    /// Its Quick Menu is the taller one ([`zones::VRCHAT_QM_TALLER`]).
    peek_taller: bool,
    /// The footprint sheet's tab, and the five minutes its graphs show.
    footprint_view: Option<crate::live_graph::LiveView>,
    footprint_minutes: panels::footprint_sheet::Minutes,
    /// Overlay Free space sheet state (batch 1212).
    free_space_tab: panels::FreeSpaceTab,
    free_space_choice: Option<crate::parts::quick_clean::Choice>,
    free_space_choice_snap: Option<Option<crate::parts::quick_clean::Choice>>,
    free_space_captures_open: bool,
    free_space_move_choice: Option<usize>,
    /// Cached freeable bytes shown on the floating Free space chip: refreshed on page open,
    /// after a background measure/clean completes, or on user selection change (never per frame).
    free_space_bytes: u64,
    /// What the chip's amount was counted from: the state, the clean's end, the plan, the captures kept, and (batch 1214, the live
    /// estimate) the rows' sizes and whether VRChat ran, which a re-measure changes alone.
    free_space_clean_key: Option<FreeSpaceKey>,
    /// The saved choice `free_space_bytes` was counted with: one made in the window counts again here too.
    free_space_choice_seen: Option<Option<crate::parts::quick_clean::Choice>>,
    free_space_measure_asked: bool,
}

/// What the panels drew since it was last taken: each egui pass of a part or a page (asked of the page worker or run here). Nothing at rest:
/// a part at rest is not drawn again, and what is not drawn is not handed to SteamVR (`vr::tests`, `flows::an_idle_*`).
#[derive(Default)]
pub struct Drawn {
    passes: std::cell::Cell<u64>,
    /// When the facts that redraw every part were last named in the log (at most once a minute).
    noted: std::cell::Cell<Option<Instant>>,
}

/// A share in percent as the usage pill says it (`panels::usage_words`: whole percents, never below 0).
fn as_said(percent: f32) -> f32 {
    let p = percent.max(0.0);
    if p.is_finite() { p.round_ties_even() } else { 0.0 }
}

/// The names of `Facts`' own fields that differ between `old` and `new` (names only: values may hold friends' names).
fn changed_facts(old: &panels::Facts, new: &panels::Facts) -> Vec<String> {
    let (a, b) = (format!("{old:#?}"), format!("{new:#?}"));
    let field = |line: &str| line.strip_prefix("    ").filter(|l| !l.starts_with(' ')).and_then(|l| l.split_once(':')).map(|(name, _)| name.to_string());
    let (mut at_a, mut at_b) = (String::new(), String::new());
    let mut names: Vec<String> = Vec::new();
    for (la, lb) in a.lines().zip(b.lines()) {
        if let Some(n) = field(la) { at_a = n; }
        if let Some(n) = field(lb) { at_b = n; }
        if la != lb {
            let name = if at_a == at_b { at_a.clone() } else { format!("{at_a}/{at_b}") };
            if !names.contains(&name) { names.push(name); }
            if at_a != at_b { break; }
        }
    }
    if names.is_empty() && a != b { names.push("(length)".to_string()); }
    names
}

/// Test builds: why the panels drew at all, in order (each pass's site, and what woke it), for tests that say nothing at
/// rest to name the cause when they fail. Nothing is kept outside tests.
#[cfg(test)]
thread_local! {
    pub(crate) static WAKES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Notes `why` in [`WAKES`] (tests only; at most 400 notes are kept).
#[inline]
pub(crate) fn wake(why: impl FnOnce() -> String) {
    #[cfg(test)]
    WAKES.with(|w| {
        let mut w = w.borrow_mut();
        if w.len() < 400 {
            w.push(why());
        }
    });
    #[cfg(not(test))]
    let _ = why;
}

impl Drawn {
    #[track_caller]
    fn pass(&self) {
        self.passes.set(self.passes.get() + 1);
        let at = std::panic::Location::caller();
        wake(|| format!("pass at mod.rs:{}", at.line())); // i18n: not shown (a test's note of what woke the panels)
    }

    /// The passes since the last take.
    pub fn take(&self) -> u64 {
        self.passes.replace(0)
    }
}

/// How long a capture asked for by name is waited for on the gallery ([`Panels::show_capture`]): its list is read again within a moment of it being saved.
const SHOWS_WITHIN: Duration = Duration::from_secs(15);
/// How long Stop says Stopping after a press while the service has not said so yet; how long the camera says the demo avatar was put on.
const STOP_SAID_FOR: Duration = Duration::from_secs(4);
const DEMO_DONE_SAID_FOR: Duration = Duration::from_secs(20);
/// How long a 3D picture length chosen on the camera's tiles is shown before the settings say it back: a save reaches them in a few frames.
const LENGTH_HELD_FOR: Duration = Duration::from_secs(3);

/// Where on the page the keyboard starts (N4N0's search page: `layout::KEY_ROWS_Y`, a little over its first row).
const KEYS_TOP: f32 = 300.0;

impl Panels {
    /// Keeps CPU page painting away from the controller loop.
    pub fn with_page_worker(mut self) -> Self { self.stage.async_pages = true; if let Some(w) = self.stage.worlds.as_mut() { w.snapshot_mode(true); } self }
    pub fn new(backend: Ctl, sharp: f32, worlds_here: bool) -> Self {
        let _ = local_offset(); // Initialize before the controller loop; later reads are atomic.
        #[cfg(not(test))]
        let media = crate::media::watcher().clone();
        // In a test, a watcher of its own that reads nothing of this computer and that no other test stands in on. On the process's, the timeline on
        // All tools showed what the machine played, moving between two pictures of one test, and a song another test stood in at its own place (batch 1206:
        // a_size_change_paints_every_control_of_the_page failing in every full run). A test that wants music stands it in on `panels.media`.
        #[cfg(test)]
        let media = std::sync::Arc::new(crate::media::Watcher::new(|| Box::new(orbiters_n4n0::media::NoMedia)));
        Self {
            backend,
            hand_asked: None,
            hand_close_asked: false,
            before_picked: Vec::new(),
            drawn: Drawn::default(),
            stage: Stage::new([1, 1], false, &media),
            media,
            list: Vec::new(),
            rested: Vec::new(),
            shell_ctx: None,
            fonts_anew: false,
            takeover: None,
            note: PictureNote::default(),
            video_asked: None,
            video_refused_seen: None,
            was_flying: false,
            stillness: pose_timer::Stillness::default(),
            gallery_to: 0.0,
            videos_asked: None,
            videos_had: 0,
            history: if cfg!(test) { panels::history_sheet::Store::default() } else { panels::history_sheet::Store::app() },
            history_copied: None,
            history_asked: None,
            gun_store: crate::avatar_gun_picker::Store::default(),
            social: Default::default(),
            faces: None,
            face_scope: None,
            social_keys_seen: None,
            social_dictation_seen: None,
            social_to_end: false,
            social_talk_max: 0.0,
            social_picking: false,
            ask_open: false,
            ask_asked: false,
            reports_asked: None,
            social_thumb: None,
            gun_picked: None,
            gun_pictures: None,
            gun_choose_seen: None,
            gun_choose_wait: None,
            avatars: crate::public_avatars::Gallery::default(),
            avatar_pictures: None,
            widgets: Default::default(),
            widget_pictures: None,
            avatars_typing: false,
            problem: Default::default(),
            avatar_favorites_asked: None,
            avatar_favorite_page: None,
            avatar_favorite_said: 0,
            avatars_cursor: Default::default(),
            avatars_keys_seen: None,
            talk_had: 0,
            talk_foot: 0.0,
            seeking: None,
            audio_outputs: Vec::new(),
            audio_outputs_coming: None,
            style_seen: None,
            clip: None,
            sheet_view: None,
            straight: false,
            to_show: None,
            view_frame: None,
            view_state: None,
            view_texture: None,
            closing_page: None,
            launcher: None,
            view_plate: Vec::new(),
            turning: None,
            hue_held: None,
            length_held: None,
            assistant_held: None,
            keep_pose_held: None,
            smoothing_held: None,
            booster_details: false,
            space_page: Default::default(),
            booster_asking: false,
            booster_held: None,
            key_caps: false,
            peek: false,
            view_taken: false,
            resume: None,
            seek_late: None,
            seek_asked: None,
            volume_held: None,
            volume_sent: None,
            volume_late: None,
            local_asked: Vec::new(),
            elastic: true,
            throw: 0.0,
            wheel_bounce: 0.0,
            scroller: Scroller::default(),
            trackpad_sheet: None,
            trace_scrolls: false,
            invited: None,
            armed: None,
            update_asked: None,
            quit_selection: Default::default(),
            deleting_state: None,
            fast_walk_pressed: None,
            copied: None,
            drag: None,
            sheet_pointer: None,
            header_pointer: None,
            pressed_late: None,
            pressed_facts: None,
            earned: std::collections::VecDeque::new(),
            pictures_window: None,
            pictures_sheet: None,
            facts_gen: 1,
            last_gpu_scroll: None,
            faces_gen: 1,
            social_faces_gen: 0,
            history_asked_key: None,
            recent_words_cache: None,
            usage_here: None,
            kept: HashMap::new(),
            kept_pages: HashMap::new(),
            trail: Vec::new(),
            navigated: false,
            page_root: None,
            going_back: false,
            worlds_opened: false,
            stick_paged: None,
            mic_meters: None,
            mic_asked: None,
            unheard_since: None,
            sound_on: Default::default(),
            talk_hears: None,
            visit_pictures: HashMap::new(),
            favorite_said: None,
            favorite_choice: None,
            favorite_account: String::new(),
            pressed_at: None,
            tab_seen: None,
            tab_cut: false,
            gallery_world_pictures: HashMap::new(),
            open: None,
            recents: Recents::default(),
            media_news: MediaNews::default(),
            media_watched: None,
            media_folders: Vec::new(),
            facts: Facts::default(),
            sharp,
            mac: false,
            mac_headset: false,
            worlds_here,
            stands_alone: false,
            hidden: false,
            drop_sent: None,
            small_here: None,
            small_here_asked: None,
            hidden_menus: HiddenMenus::default(),
            talking: false,
            ask_press: None,
            asked_shown: None,
            started: Instant::now(),
            clock: None,
            turn_at: None,
            bloom: Bloom::default(),
            back_place: None,
            hint_place: None,
            takeover_place: None,
            menu_typing: true,
            menu_typed: None,
            reported: None,
            request_seen: None,
            assistant_seen: None,
            assistant_wait: None,
            serving: false,
            art: None,
            camera_right: false,
            stop_asked: None,
            camera_finding: false,
            camera_line_up: panels::LineUp::Hidden,
            line_up_result: None,
            line_up_done: false,
            line_up_reset: false,
            camera_more: false,
            camera_framing_open: false,
            video_last_shown: None,
            camera_tools_held: None,
            camera_reposition: None,
            camera_dragging: false,
            reposition_asked: false,
            dismiss_camera: false,
            web: None,
            share: Default::default(),
            share_held: None,
            backspace_held: None,
            stands: false,
            share_asking: None,
            share_thumb: None,
            share_thumb_coming: None,
            web_for: None,
            web_from_view: false,
            web_ahead: None,
            web_spare: None,
            web_spare_at: None,
            web_remembered: Vec::new(),
            some_went: false,
            demo_done: None,
            #[cfg(test)]
            opened_in_browser: Vec::new(),
            hidden_from_snap: None,
            peek_client: None,
            peek_menus: None,
            peek_taller: false,
            footprint_view: None,
            footprint_minutes: Default::default(),
            free_space_tab: panels::FreeSpaceTab::Clean,
            free_space_choice: None,
            free_space_choice_snap: None,
            free_space_captures_open: false,
            free_space_move_choice: None,
            free_space_bytes: 0,
            free_space_clean_key: None,
            free_space_choice_seen: None,
            free_space_measure_asked: false,
        }
    }

    /// These parts are a screen's windows (over VRChat in desktop mode). A layered window is given to Windows whole, and a Mac's panel copied whole, for
    /// any strip of it that changed: the 13 steps of the lit tab's pill were 13 whole windows a tab switch (review of 9fd6c694). So no slide here, a cut,
    /// until a window can be shown in part. A headset's texture takes its changed rows alone and keeps the slide.
    #[cfg_attr(not(any(test, windows)), allow(dead_code))]
    pub fn in_windows(mut self) -> Self {
        self.tab_cut = true;
        self
    }

    /// These parts are in a Mac's headset: what needs SteamVR's play space or the eyes' picture is not there.
    pub fn in_a_macs_headset(&mut self) {
        self.mac_headset = true;
        self.facts.mac_headset = true;
    }

    /// These parts are on a Mac's screen: nothing of a headset is offered, and a 3D picture only where its engine gives VRChat's stream camera (`LauncherState::camera`).
    #[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
    pub fn on_a_mac(mut self) -> Self {
        self.mac = true;
        self.tab_cut = true;
        self.facts.mac = true;
        // (a Mac's trackpad and pointer, read afterwards from a real hand's session)
        self.trace_scrolls = true;
        self
    }

    /// The capture turning on the sheet is drawn straight to the screen, in a layer the caller lays in the page's window ([`Panels::live_view`]).
    #[cfg(target_os = "macos")]
    pub fn draws_straight(mut self) -> Self {
        self.straight = true;
        self
    }

    pub fn open_menu(&self) -> Option<Around> {
        self.open
    }

    /// Nothing shows.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.takeover.is_none()
    }

    #[cfg(target_os = "macos")]
    fn keeps_window(&self, zone: Zone) -> bool {
        self.all().any(|panel| panel.zone == zone)
            || !matches!(zone, Zone::SheetBack | Zone::Takeover | Zone::SheetHint | Zone::SheetCorner | Zone::SheetPeek)
                && self.rested.iter().any(|rest| rest.panel.zone == zone)
    }

    /// Every part, the sheet's last: its page in front.
    pub fn all(&self) -> impl Iterator<Item = &Panel> {
        self.list.iter().chain(self.takeover.iter())
    }

    /// The sheet is open.
    /// Where the person is, told to the usage statistics when it changed: `qm`, `wheel` or `camera` for the menu up, then the sheet on it and
    /// N4N0's page on that (`qm/Menu/Music`), `closed` with no menu up. A comparison a frame; a name only on a change.
    fn note_screen(&mut self) {
        let sheet = self.open.and(self.facts.sheet);
        let page = matches!(sheet, Some(Sheet::Menu | Sheet::Results)).then_some(self.stage.host.menu.page);
        let here = (self.open, sheet, page);
        if self.usage_here == Some(here) || !crate::usage::enabled() {
            return;
        }
        self.usage_here = Some(here);
        let menu = match self.open {
            None => "closed",
            Some(Around::QuickMenu) => "qm",
            Some(Around::Wheel) => "wheel",
            Some(Around::Camera) => "camera",
        };
        let sheet = sheet.map(|s| format!("{s:?}")).unwrap_or_default();
        let page = page.map(|p| crate::usage::stable_name(&format!("{p:?}"))).unwrap_or_default();
        crate::usage::enter(&crate::usage::screen_name([menu.into(), sheet.into(), page.into()]));
    }

    pub fn sheet_open(&self) -> bool {
        self.takeover.is_some()
    }

    /// What a stick does where a laser is on part `panel` (its index in [`Panels::all`]) at `uv`: on the 3D worlds' page, moves in the capture in its hole or flips its
    /// captures on the side panel (K-small-stick, K-carousel). Nothing anywhere else: the stick is VRChat's there.
    pub fn stick_spot(&self, panel: usize, uv: [f32; 2]) -> Option<super::worlds::panel::StickSpot> {
        let part = self.all().nth(panel)?;
        if part.zone != Zone::Takeover || self.facts.sheet != Some(Sheet::Worlds) {
            return None;
        }
        let at = part.to_logical(uv);
        self.stage.worlds.as_ref()?.stick_spot(at.x, at.y)
    }

    /// A stick taken on the carousel, side to side (-1 to 1; 0 when none is): flips the captures, once a push and on while held. Whether it flipped.
    pub fn flip_stick(&mut self, x: f32) -> bool {
        let Some(worlds) = self.stage.worlds.as_mut() else { return false };
        let flipped = worlds.flip_stick(x);
        if flipped {
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        flipped
    }

    /// Whether the captions show now: with a page up, only where the page would cover them. The Quick Menu's caption is one of its side tiles, which stay beside a page
    /// (OWNER DECISION, Enzo repeatedly, latest 2026-11-13; AGENTS.md, "Owner decisions"): it lies beside the page in every layout, and goes only if it would lie under it.
    fn caption_shown(&self, caption: &Placed) -> bool {
        if caption.zone == Zone::QmCaption && panels::quit_shown(&self.facts) && panels::quit_expand::expanded(&self.facts) {
            return false;
        }
        if self.takeover.is_none() {
            return true;
        }
        // The wheel's and the camera's captions lie behind a page as before: theirs is another plane.
        if caption.zone != Zone::QmCaption {
            return false;
        }
        let page = [self.back_place, self.takeover_place].into_iter().flatten().map(|p| p.rect);
        !page.into_iter().any(|r| r.intersects(caption.rect))
    }

    /// The mouse points at the parts rather than at VRChat's wheel: the veil comes over the wheel. Nothing changes for what is not on the wheel.
    pub fn set_pointing(&mut self, pointing: bool, live: bool) {
        let show = pointing && !self.hidden && !self.peek;
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::WheelVeil) {
            if panel.shown != show {
                panel.shown = show;
                if show {
                    panel.appear = Appear::new(0, live);
                }
            }
        }
    }

    /// A microphone chosen on their page, for what the page chooses it for.
    fn mic_pick(&mut self, which: Option<usize>) {
        let facts = self.action_facts();
        let (on, Some(id)) = (facts.mic_use, panels::mic_picked(&facts.mics, which)) else { return };
        match on {
            panels::MicUse::N4n0 => self.backend.patch_settings(serde_json::json!({ "n4n0": { "mic_device": id } })),
            panels::MicUse::Recordings => self.backend.patch_settings(serde_json::json!({ "performance": { "mic_device": id } })),
            panels::MicUse::Windows if id.is_empty() => {}
            panels::MicUse::Windows => self.mic_default(id),
        }
    }

    /// "N4N0 hears nothing": it listens to the microphone sound comes in on, at once, or every one shows to choose from.
    fn talk_mic(&mut self, snap: &Snapshot) {
        match self.action_facts().talk_hears.clone() {
            Some((id, _)) => {
                self.backend.patch_settings(serde_json::json!({ "n4n0": { "mic_device": id } }));
                self.unheard_since = None;
                if !snap.n4n0.listening {
                    self.backend.n4n0(N4n0Command::AskRetry);
                }
            }
            None => {
                self.facts.mic_use = panels::MicUse::N4n0;
                self.open_page(Target::Microphones, snap);
            }
        }
    }

    /// A microphone made Windows' default, off this thread: it is COM, and may take a moment. It shows chosen at once, and Windows' next reading says if it took.
    fn mic_default(&mut self, id: String) {
        self.mic_asked = Some(id.clone());
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
        }
        std::thread::Builder::new().name("orbit-mic-default".into()).spawn(move || { // i18n: not shown (a thread's name)
            use crate::audio_devices::{set_default, ROLES};
            if let Err(e) = ROLES.iter().try_for_each(|role| set_default(&id, *role)) {
                super::vr_log::line(&format!("mic: Windows did not take {id}: {e}")); // i18n: not shown (a log's line)
            }
        }).or_log("a thread could not be started");
    }

    /// The page of microphones, each turn it shows: what they hear now.
    fn follow_mics(&mut self, snap: &Snapshot, seconds: f32) {
        if self.facts.sheet != Some(Sheet::Mics) {
            self.follow_unheard(snap);
            return;
        }
        let Some(meters) = self.mic_meters.as_ref() else { return };
        meters.looked_at();
        let levels = meters.levels();
        if self.mic_asked.as_deref() == levels.default_id.as_deref() {
            self.mic_asked = None;
        }
        let chosen = self.mic_asked.clone().or_else(|| levels.default_id.clone());
        // VRChat's: by the name its log gives, else Windows' default as it is.
        let vrchat = snap.vrchat.world.microphone.as_deref().and_then(|name| levels.mics.iter().find(|m| m.endpoint.name == name)).map(|m| m.endpoint.id.clone()).or_else(|| levels.default_id.clone());
        let tiles: Vec<panels::MicTile> = levels
            .mics
            .iter()
            .map(|mic| {
                let was = self.facts.mics.iter().find(|m| m.id == mic.endpoint.id).map_or(0.0, |m| m.level);
                let level = mic.peak.map(|peak| crate::pages::mic_grid::settled(was, crate::pages::mic_grid::fill_of(peak), seconds));
                panels::MicTile { id: mic.endpoint.id.clone(), name: mic.endpoint.name.clone(), level: level.unwrap_or(0.0), can_hear: level.is_some(), opening: mic.opening, default: chosen.as_deref() == Some(mic.endpoint.id.as_str()), vrchat: vrchat.as_deref() == Some(mic.endpoint.id.as_str()) }
            })
            .collect();
        let changed = levels.read != self.facts.mics_read
            || tiles.len() != self.facts.mics.len()
            || tiles.iter().zip(&self.facts.mics).any(|(a, b)| (a.level - b.level).abs() > 0.01 || (&a.id, &a.name, a.default, a.vrchat, a.opening, a.can_hear) != (&b.id, &b.name, b.default, b.vrchat, b.opening, b.can_hear));
        let voice = (snap.settings.performance.record_mic, snap.settings.performance.mic_device.clone(), snap.settings.n4n0.mic_device.clone());
        let settings_changed = voice != (self.facts.voice_on, self.facts.voice_mic.clone(), self.facts.n4n0_mic.clone());
        if changed || settings_changed {
            self.facts.mics = tiles;
            self.facts.mics_read = levels.read;
            (self.facts.voice_on, self.facts.voice_mic, self.facts.n4n0_mic) = voice;
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
    }

    /// While N4N0's conversation says that nothing is heard from its microphone, the others are listened to as well, for one sound
    /// comes in on: offered in one press ([`panels::Facts::talk_hears`]). For a minute; nothing they hear is kept, only that one did.
    fn follow_unheard(&mut self, snap: &Snapshot) {
        const LOOKED_FOR: Duration = Duration::from_secs(60);
        /// A peak a voice reaches, and how many readings of it make sure of one.
        const HEARD: f32 = 0.03;
        const SURE: u32 = 6;
        let unheard = self.n4n0_open() && matches!(self.facts.talk, panels::TalkNow::Silent | panels::TalkNow::Unheard);
        if !unheard {
            // Nothing keeps them open with the page gone, and nothing they hear is kept.
            (self.mic_meters, self.unheard_since, self.talk_hears) = (None, None, None);
            self.sound_on.clear();
            return;
        }
        if self.unheard_since.get_or_insert_with(Instant::now).elapsed() > LOOKED_FOR {
            self.mic_meters = None;
            return;
        }
        let meters = self.mic_meters.get_or_insert_with(crate::audio_devices::Meters::start);
        meters.looked_at();
        let levels = meters.levels();
        for mic in &levels.mics {
            if mic.peak.is_some_and(|peak| peak >= HEARD) && Some(&mic.endpoint.name) != snap.n4n0.voice.silent.as_ref() && !panels::loops_back(&mic.endpoint.name) {
                *self.sound_on.entry(mic.endpoint.id.clone()).or_default() += 1;
            }
        }
        // The one that hears most, kept once offered: a button does not change under the laser.
        if self.talk_hears.as_ref().is_none_or(|(id, _)| !levels.mics.iter().any(|m| m.endpoint.id == *id)) {
            let most = levels.mics.iter().filter_map(|m| Some((*self.sound_on.get(&m.endpoint.id)?, m))).filter(|(n, _)| *n >= SURE).max_by_key(|(n, _)| *n);
            self.talk_hears = most.map(|(_, m)| (m.endpoint.id.clone(), m.endpoint.name.clone()));
        }
    }

    /// What is on the sheet, for a note in the log.
    pub fn doing(&self) -> String {
        format!("sheet {:?}, page {:?}, parts {}", self.facts.sheet, self.stage.host.menu.page, self.list.len()) // i18n: not shown (a note in the log)
    }

    /// Sets the desktop window client size used to place the "Show Orbiters" pill (`None` in VR).
    pub fn set_peek_client(&mut self, client: Option<egui::Vec2>) {
        self.peek_client = client;
    }

    /// Where VRChat's Quick Menu and its wheel are in that window: their centres and units; and whether the first is the taller one.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn set_peek_menus(&mut self, menus: [(egui::Pos2, f32); 2], taller: bool) {
        self.peek_menus = Some(menus);
        self.peek_taller = taller;
    }

    /// The wheel's Show where the wheel is.
    fn wheel_show(&self) -> Option<Placed> {
        zones::wheel_show_at(self.peek_client.map(|client| (client, self.peek_menus.map_or_else(|| zones::frame(Around::Wheel, client), |menus| menus[1]))))
    }

    /// The menus are our own until VRChat has an instance, or VRChat's own again.
    pub fn set_before(&mut self, before: Option<before::Shown>) {
        let was = std::mem::replace(&mut self.facts.before, before);
        if was == before {
            return;
        }
        if was.is_some() != before.is_some() {
            // Whether they are hidden is asked anew: ours never are.
            self.hidden_from_snap = None;
            self.paint_all_again();
            return;
        }
        for panel in self.list.iter_mut().filter(|p| matches!(p.zone, Zone::WheelMenu | Zone::QmBefore)) {
            panel.dirty = true;
        }
    }

    /// Syncs hidden mode from `snap.settings.orbit.hidden` (the Quick Menu's) and `hidden_wheel` on startup or external settings change.
    fn sync_hidden(&mut self, snap: &Snapshot) {
        let want = HiddenMenus { quick_menu: snap.settings.orbit.hidden, wheel: snap.settings.orbit.hidden_wheel };
        if self.hidden_from_snap != Some(want) {
            self.hidden_from_snap = Some(want);
            self.hidden_menus = want;
            let now = self.hidden_for(self.open);
            self.hidden = now;
            self.peek = now;
            self.facts.hidden = now;
            self.facts.peek = now;
        }
    }

    /// Whether what is ours around `menu` is hidden: the wheel's ring has its own Hide, the Quick Menu's (with the camera's, and with no menu up) another.
    fn hidden_for(&self, menu: Option<Around>) -> bool {
        // Our own menus are all there is before VRChat's: nothing under them to reach.
        if self.facts.before.is_some() {
            return false;
        }
        match menu {
            Some(Around::Wheel) => self.hidden_menus.wheel,
            _ => self.hidden_menus.quick_menu,
        }
    }

    /// Where the "Show Orbiters" pill goes: above the top-right of VRChat's Quick Menu group, never over any VRChat UI.
    fn peek_placed(&self) -> Option<Placed> {
        let size = panels::show_pill_size(&self.facts);
        match self.peek_client {
            Some(client) => zones::show_pill_at(client, self.peek_menus.map_or_else(|| zones::quick_menu(client), |menus| menus[0]), self.peek_taller, size.x, size.y),
            None => Some(Placed { zone: Zone::SheetPeek, rect: zones::show_pill_units(size.x, size.y), center: egui::pos2(0.0, 0.0), unit: 1.0 }),
        }
    }

    /// Switches persistent hidden mode around the menu open and saves it: `settings.orbit.hidden_wheel` for the wheel's ring, `settings.orbit.hidden` for the rest.
    fn set_hidden(&mut self, hidden: bool) {
        let changed = self.hidden != hidden || self.peek != hidden || self.hidden_for(self.open) != hidden;
        let wheel = self.open == Some(Around::Wheel);
        if wheel { self.hidden_menus.wheel = hidden } else { self.hidden_menus.quick_menu = hidden }
        self.hidden = hidden;
        self.peek = hidden;
        self.facts.hidden = hidden;
        self.facts.peek = hidden;
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.shown = if hidden {
                matches!(panel.zone, Zone::SheetPeek | Zone::WheelHide)
            } else {
                panel.zone != Zone::SheetPeek
                    && panel.zone.group().is_none()
                    && panel.zone != Zone::WheelVeil
                    && panel.zone != Zone::SheetHint
            };
            if matches!(panel.zone, Zone::SheetPeek | Zone::SheetBack | Zone::WheelHide | Zone::WingName) {
                panel.dirty = true;
            }
        }
        if hidden && self.open == Some(Around::QuickMenu) && !self.list.iter().any(|p| p.zone == Zone::SheetPeek) {
            if let Some(placed) = self.peek_placed() {
                let mut part = self.part(placed, 0, false);
                part.shown = true;
                self.list.push(part);
            }
        }
        if changed {
            let key = if wheel { "hidden_wheel" } else { "hidden" }; // i18n: not shown (a setting's name)
            self.backend.patch_settings(serde_json::json!({ "orbit": { key: hidden } }));
        }
    }

    /// Leaves hidden mode (e.g. when an explicit request opens a standalone or overlay page).
    pub fn unhide(&mut self) {
        if self.hidden || self.peek {
            self.set_hidden(false);
        }
    }

    /// An explicit request opens `menu` (the standalone menu, by a shortcut or the service): only that menu's own Hide is undone, under its own
    /// saved key. Before (CT7), the menu still open was unhidden instead: All tools asked for while the wheel was hidden and up saved the wheel's
    /// Hide as off, and its ring was back at the next wheel. The other menu's Hide stays until the person shows it again.
    pub fn unhide_for(&mut self, menu: Option<Around>) {
        if menu == self.open {
            self.unhide();
            return;
        }
        if !self.hidden_for(menu) {
            return;
        }
        let wheel = menu == Some(Around::Wheel);
        if wheel { self.hidden_menus.wheel = false } else { self.hidden_menus.quick_menu = false }
        let key = if wheel { "hidden_wheel" } else { "hidden" }; // i18n: not shown (a setting's name)
        self.backend.patch_settings(serde_json::json!({ "orbit": { key: false } }));
    }

    /// Hidden, all that shows around VRChat's menu `menu`: the one button that brings the rest back. Only the person's own Hide does this, never a page opening: the side
    /// tiles stay while a page is up (OWNER DECISION, Enzo repeatedly, latest 2026-11-13; AGENTS.md, "Owner decisions").
    pub fn way_back(&self, menu: Option<Around>, places: &mut Vec<Placed>) {
        if !self.hidden_for(menu) {
            return;
        }
        match menu {
            Some(Around::Wheel) if self.takeover.is_none() => {
                places.clear();
                places.extend(self.wheel_show());
            }
            Some(Around::QuickMenu) if self.takeover.is_none() => {
                places.clear();
            }
            _ => {}
        }
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Pixel density of the panels' canvases and the stage, the same in every mode: text drawn for half of it was blurred in a headset
    /// (batch 1235, what Optimized did until then).
    pub(super) fn effective_sharp(&self) -> f32 {
        self.sharp
    }

    /// Keeps a part that leaves the menu, for the next opening. One for a zone: the platform has one overlay or window for a zone, which holds the picture of the part last
    /// shown there. Its pictures of the gallery go as they went (they are let go with the sheet); what plays's stays, so that the part need not paint for it again.
    fn rest(&mut self, mut panel: Panel) {
        let art = self.art.as_ref().map(|(key, _)| key.as_str());
        let thumb = self.share_thumb.as_ref().map(|(key, _)| key.as_str());
        panel.pictures.retain(|key, _| panel.zone != Zone::Takeover && (art == Some(key.as_str()) || thumb == Some(key.as_str())));
        self.rested.retain(|r| r.panel.zone != panel.zone);
        self.rested.push(Rested { panel, since: Instant::now() });
        self.hold_at_most(rests_hold());
    }

    /// Lets go of the parts kept longest until the accounted storage is at most `bytes`, including when the newest part alone exceeds the budget.
    fn hold_at_most(&mut self, bytes: usize) {
        let mut held: usize = self.rested.iter().map(|r| r.panel.bytes()).sum();
        while held > bytes && !self.rested.is_empty() {
            // In the order they were kept: the first is the one kept longest.
            held -= self.rested.remove(0).panel.bytes();
            // Told to the paint worker at the next turn, when every part is in its place again: one on its way from the menu to those kept is in neither now.
            self.some_went = true;
        }
    }

    /// A part for `placed`: the one kept from an earlier opening when it is the same part of the same size ([`Panel::wake`]), a new one otherwise. A part kept of another size
    /// goes: the platform's picture for its zone is replaced now.
    fn part(&mut self, placed: Placed, order: usize, live: bool) -> Panel {
        let sharp = self.effective_sharp();
        let uses_shell = !matches!(placed.zone, Zone::Takeover | Zone::SheetBack);
        if let Some(at) = self.rested.iter().position(|r| r.panel.zone == placed.zone) {
            let mut kept = self.rested.remove(at).panel;
            if kept.fits(&placed, sharp) {
                let renew_shared = if self.fonts_anew {
                    Some(uses_shell.then(|| self.shell_ctx.get_or_insert_with(super::SharedCtx::new).clone()))
                } else {
                    None
                };
                kept.wake(placed, order, live, renew_shared);
                return kept;
            }
        }
        if uses_shell {
            let shared = self.shell_ctx.get_or_insert_with(super::SharedCtx::new).clone();
            return Panel::new_with_shared(placed, sharp, order, live, Some(shared));
        }
        Panel::new(placed, sharp, order, live)
    }

    /// Evicts idle sheet/panel caches and font atlases once menus stay closed in VR so idle RAM and VRAM stay minimal.
    pub(crate) fn evict_idle_caches(&mut self, keep_worlds: bool) {
        self.rested.clear();
        self.stage.cache.clear();
        self.stage.retired.clear();
        self.stage.sheet_picture = None;
        if !keep_worlds {
            self.stage.worlds = None;
        }
        if let Some(f) = self.faces.as_mut() {
            // Those the menus showed last (1.5 MB at most): read again from the disk, they came a few frames after the menu (batch 1233).
            f.trim_to(FACES_AT_REST);
        }
        // The gallery's on screen and at its top likewise, not the rows around them.
        match self.pictures_window {
            Some((first, last, _)) => self.recents.keep_with_top(first, last),
            None if self.facts.sheet == Some(Sheet::All) => {}
            None => self.recents.rest(),
        }
        self.gun_pictures = None;
        self.avatar_pictures = None;
        self.widget_pictures = None;
        self.launcher = None;
        if self.stage.worlds.is_none() {
            // Their textures went with it.
            self.visit_pictures.clear();
            self.gallery_world_pictures.clear();
            self.stage.canvas.renew();
            self.stage.remote_pictures = crate::worlds::Pictures::new(self.stage.canvas.ctx()).within(super::PICTURES_HOLD);
            self.stage.host = MenuHost::with_media(self.stage.canvas.ctx().clone(), self.media.clone()).holding(orbiters_n4n0::MenuHolder::Panels);
            self.stage.painter = page_painter::Painter::with_context(self.stage.px, self.stage.canvas.ctx().clone());
        } else {
            self.stage.canvas.release_sw_buffers();
            self.stage.painter.keep_canvases(Vec::new());
        }
        self.shell_ctx = None;
    }

    /// Lets go of the parts kept for longer than [`RESTS_FOR`]. Every turn, menus up or not: with none kept it does nothing.
    pub fn let_go(&mut self, now: Instant) {
        let kept = self.rested.len();
        let keep = rests_for();
        self.rested.retain(|r| now.saturating_duration_since(r.since) < keep);
        if std::mem::take(&mut self.some_went) || self.rested.len() < kept {
            self.parts_went();
        }
    }

    /// Parts were let go of, and every other is in its place: what the paint worker kept for them goes too, and with the last of all, menus closed, the pictures of the pages seen.
    fn parts_went(&mut self) {
        let there = self.list.iter().chain(&self.takeover).chain(self.rested.iter().map(|r| &r.panel)).map(|p| p.canvas.id).collect();
        self.stage.painter.keep_canvases(there);
        if self.rested.is_empty() && self.is_empty() {
            self.stage.cache.clear();
            self.stage.retired.clear();
            self.stage.sheet_picture = None;
            self.shell_ctx = None;
        }
    }

    /// What its caches hold, in bytes ([`super::held_bytes`]): the pictures of pages lately seen, the parts kept from menus that closed, the parts up, and the textures pages are
    /// drawn with (pictures fetched, and the fonts' atlas).
    pub fn held_bytes(&self) -> Vec<(&'static str, u64)> {
        let pages: usize = self.stage.cache.iter().chain(&self.stage.retired).map(|f| f.bytes()).sum();
        let up: usize = self.list.iter().chain(&self.takeover).map(Panel::bytes).sum();
        vec![("pages", pages as u64), ("resting parts", self.resting().1 as u64), ("parts up", up as u64), ("page textures", super::texture_bytes(&self.stage.painter.ctx)), ("faces", self.faces.as_ref().map_or(0, |f| f.bytes()) as u64)] // i18n: not shown (names in a log)
    }

    /// How many parts are kept from menus that closed, and the bytes they hold.
    pub fn resting(&self) -> (usize, usize) {
        (self.rested.len(), self.rested.iter().map(|r| r.panel.bytes()).sum())
    }

    /// Every part of the menu up, and the sheet's page, leave it.
    fn rest_all(&mut self) {
        let leaving: Vec<Panel> = self.list.drain(..).chain(self.takeover.take()).collect();
        for panel in leaving {
            self.rest(panel);
        }
        if self.fonts_anew && self.list.is_empty() && self.takeover.is_none() {
            self.shell_ctx = None;
        }
    }

    #[cfg(windows)]
    fn video_visibility(&mut self, snap: &Snapshot, from_vr: bool, shown: bool) {
        let status = &snap.video_rec;
        // A first-person video is shown by the capsule at the top of the view (`floating::rec`), not by the camera's tile.
        if status.first_person || status.capsule || status.from_vr != from_vr || status.desktop_badge || !matches!(status.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording) {
            if !status.desktop_badge && !status.first_person && !status.capsule {
                self.video_last_shown = None;
            }
            return;
        }
        // A visible window can still carry the previous texture while the painter runs
        // or after SteamVR refused its replacement. Only count the submitted indicator.
        let shown = shown && self.all().find(|p| p.zone == Zone::CameraVideo && p.painted)
            .and_then(|p| p.displayed.as_ref()).is_some_and(|facts| {
                facts.camera.video_session == status.session && facts.camera.mic == status.microphone(snap.settings.video.microphone)
                    && matches!(facts.camera.video_state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording)
            });
        if !shown {
            if self.video_last_shown.take().is_some() { self.backend.video_indicator(status.session, 0); }
        } else if self.video_last_shown.is_none_or(|(session, at)| session != status.session || at.elapsed() >= Duration::from_millis(350)) {
            self.video_last_shown = Some((status.session, Instant::now()));
            self.backend.video_indicator(status.session, orbiters_core::clock::now_ns());
        }
    }

    /// Heartbeat for the floating desktop recording badge while recording VRChat's desktop window (`window_mode`).
    #[cfg(any(windows, target_os = "macos"))]
    fn video_badge_visibility(&mut self, snap: &Snapshot, shown: bool) {
        let status = &snap.video_rec;
        if status.from_vr || !status.desktop_badge || !matches!(status.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording) {
            if status.desktop_badge || status.state == crate::state::VideoRecState::Idle {
                self.video_last_shown = None;
            }
            return;
        }
        if !shown {
            if self.video_last_shown.take().is_some_and(|(session, _)| session == status.session) {
                self.backend.video_indicator(status.session, 0);
            }
        } else if self.video_last_shown.is_none_or(|(session, at)| session != status.session || at.elapsed() >= Duration::from_millis(350)) {
            self.video_last_shown = Some((status.session, Instant::now()));
            self.backend.video_indicator(status.session, orbiters_core::clock::now_ns());
        }
    }

    /// What is open: parts for it in the places `places` gives, or none. Whatever was held lets go.
    pub fn set_open(&mut self, around: Option<Around>, places: Vec<Placed>, snap: &Snapshot) {
        self.sync_hidden(snap);
        if around != self.open {
            self.armed = None;
            self.deleting_state = None;
            // Best look: the menu opens, the helper that plays the background's openings is started now, for the page opened next, and kept while it is up.
            if self.open.is_none() != around.is_none() {
                ground::menu_up(around.is_some());
            }
            // Enzo: a view held in a hand stays, and the menu comes back where it was, to go on through the worlds or the pictures.
            if self.open.is_some() && self.view_taken {
                if let Some(sheet) = self.facts.sheet.filter(|s| matches!(s, Sheet::Worlds | Sheet::Pictures)) {
                    self.resume = Some((sheet, self.facts.sheet_title.clone(), self.facts.gallery_scroll));
                }
            }
            // Persisted hidden mode survives across menu openings until "Show Orbiters" is pressed or a page is explicitly requested: the one of the menu opening.
            self.hidden = self.hidden_for(around);
            self.peek = self.hidden;
            self.facts.hidden = self.hidden;
            self.facts.peek = self.hidden;
            self.share_asking = None;
            self.stop_talking();
            self.facts.pointed = None;
            self.stop_clip();
            // Here, not at the next `follow`: no turn follows with no menu up, and a menu closed over a 3D picture kept its GPU device,
            // its splats and its threads (280 MB of graphics memory) until the next menu opened (batch 1233).
            self.stop_sheet_view();
            self.closing_page = None;
            if let Some(page) = self.launcher.as_mut() {
                page.hidden(&self.backend, false);
            }
            self.facts.sheet = None;
            // The menu went: nothing of Worlds' page turns or loads behind it (the desktop's loop no longer calls `follow` with no menu up).
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.set_shown(false);
            }
            // Whatever was held ends, done by nobody: a menu going away is no let-go (OVL2-17).
            self.cancel();
            self.stage.epoch = self.stage.epoch.wrapping_add(1);
            self.stage.painter.cancel_page(self.stage.epoch);
            self.stage.painter.retain_parts(&[]);
            self.stage.sheet_picture = None;
            self.stage.navigation = None;
            self.stage.stale = false;
            self.rest_all();
            self.open = around;
            self.bloom = Bloom::default();
            self.menu_typing = false;
            self.avatars_typing = false;
            self.social.typing = false;
            self.problem.leave();
            // Said here: no `follow` comes with no menu up, and a closed menu was counted as an open one until the next.
            if around.is_none() {
                self.note_screen();
            }
        }
        if self.some_went || !self.rested.is_empty() {
            self.let_go(Instant::now());
        }
        if around.is_none() {
            self.rest_all();
            self.facts.sheet = None;
            return;
        }
        // What has nothing to do now is not there: a Stop with no recording, the camera's scanning corners, its page, its button.
        let mut places = places;
        places.retain(|p| !p.zone.only_while_needed() || self.needed(p.zone));
        // Quit everything pressed once (batch 1218 O10): its round button grows outwards into the chain of what closes, its spot kept for the second press.
        if self.armed.is_some_and(|(a, at)| a == Action::QuitAll && at.elapsed() < ARM_FOR) && !snap.quit_all.state.under_way() {
            for p in places.iter_mut().filter(|p| p.zone == Zone::QmQuit) {
                p.rect = panels::quit_expand::grown(p.rect, p.unit, panels::quit_expand::running_in_headset(snap));
            }
        }
        // The caption's words stand over the update button while there is one.
        panels::over_the_update(&mut places, &self.facts);
        let live = !snap.settings.reduce_motion;
        // OWNER DECISION, DO NOT REMOVE: the Quick Menu's side tiles (the wing, or the strip in that layout, its caption and Stop) STAY while a page is open, on either
        // hand, to see and to point at. Enzo asked for this repeatedly (2026-11-09; again 2026-11-13: "I asked multiple time to make the side tiles on the quick menu stay
        // even when a page is open"); 2026-11-11's F8 had them go and is overruled. They stand off the page (`vr::clear_of_sheet`), and pressing the open tool's tile
        // closes its page. See AGENTS.md, "Owner decisions". Tests: `flows::the_side_tiles_stay_while_a_page_is_up`, `vr::tests::side_tiles_stay_beside_a_page`.
        // Opened from the wheel, the sheet is all that shows: the ring's cut-off cells would stick out from under it (those are not the Quick Menu's side tiles).
        // Around VRChat's camera its tiles stay: what it reads is beside them.
        if self.takeover.is_some() && around == Some(Around::Wheel) {
            places.clear();
        }
        // In hidden mode with no sheet open, only the "Show Orbiters" pill is drawn around VRChat's menu.
        if self.hidden && self.takeover.is_none() {
            match around {
                Some(Around::QuickMenu) => places.clear(),
                Some(Around::Wheel) => {
                    // Only its Show, bent along the top of VRChat's wheel (batch 1213).
                    places.retain(|p| p.zone == Zone::WheelHide && zones::is_wheel_show(p));
                    if places.is_empty() {
                        places.extend(self.wheel_show());
                    }
                }
                _ => {}
            }
        }
        let back = self.takeover.is_some().then_some(self.back_place).flatten();
        // The "Show Orbiters" pill sits above the top-right of VRChat's Quick Menu group (never over any VRChat surface),
        // present whenever a sheet is open (ready to show on Hide) or whenever the Quick Menu opens in hidden mode.
        let peek = if self.facts.before.is_none() && (back.is_some() || self.hidden && around == Some(Around::QuickMenu)) {
            self.peek_placed()
        } else {
            None
        };
        // In a headset All tools' status and usage pills float over its top edge, out of its head (batch 1205): placed from the head, as the way back is.
        let corner = back.and_then(|back| corner_placed(&self.facts, back));
        // On the desktop VRChat lights what lies under the pointer, sheet or no sheet. Where the wing leaves the row under its tabs free.
        let band = self.hint_place.filter(|_| back.is_some() && around == Some(Around::QuickMenu) && self.facts.desktop && !places.iter().any(|p| p.zone == Zone::QmStrip));
        places.extend(back);
        places.extend(band);
        places.extend(corner);
        places.extend(peek);
        // The page itself first: the head and the band below are placed from where it goes.
        self.follow_page_place();
        // Moved or another size: the parts of a size stay as they are, those changed are made anew.
        let unchanged = self.list.len() == places.len() && self.list.iter().zip(&places).all(|(a, b)| a.placed == *b);
        if !unchanged {
            let first = self.list.is_empty();
            // Best look: the background plays its opening as the menu opens with a sheet (not as a sheet is only moved or sized).
            if !self.list.iter().any(|p| p.zone == Zone::SheetBack) && places.iter().any(|p| p.zone == Zone::SheetBack) {
                ground::replay();
            }
            let mut old: Vec<Panel> = std::mem::take(&mut self.list);
            let mut list = Vec::with_capacity(places.len());
            for (i, placed) in places.into_iter().enumerate() {
                if let Some(at) = old.iter().position(|p| p.zone == placed.zone && p.placed.rect.size() == placed.rect.size()) {
                    let mut kept = old.swap_remove(at);
                    kept.placed = placed;
                    list.push(kept);
                } else {
                    // The first parts of an opening come in one after the other; one that joins them later is there at once.
                    let (order, live) = if first { (i, live) } else { (0, false) };
                    let mut part = self.part(placed, order, live);
                    // A sheet coming out of what was pressed: its own parts (its back and head, the pills over it) come with its page, on the page's spring: one
                    // thing, not a page landing on a back already there. A sheet nothing was pressed for comes as it did: these at once, its page on its spring.
                    if matches!(placed.zone, Zone::SheetBack | Zone::SheetHint | Zone::SheetCorner | Zone::SheetPeek) {
                        if let Some(page) = self.takeover.as_ref().filter(|page| page.appear.morph().is_some()) {
                            part.appear = page.appear;
                        }
                    }
                    list.push(part);
                }
            }
            self.list = list;
            // What this opening no longer shows may come back in it, or in the next.
            for panel in old {
                self.rest(panel);
            }
        }
        // In hidden mode only the "Show Orbiters" pill is shown; otherwise SheetPeek stays hidden.
        let hidden = self.hidden || self.peek;
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if hidden {
                panel.shown = matches!(panel.zone, Zone::SheetPeek | Zone::WheelHide);
            } else if panel.zone == Zone::SheetPeek {
                panel.shown = false;
            }
        }
        // The Quick Menu again, with a view still in a hand: where it was.
        if around == Some(Around::QuickMenu) && self.takeover.is_none() {
            match self.resume.take().filter(|_| self.view_taken && !self.hidden) {
                Some((sheet, title, scroll)) => self.open_again(sheet, &title, scroll, snap),
                None => {}
            }
        }
    }

    /// A sheet as it was left.
    fn open_again(&mut self, sheet: Sheet, title: &str, scroll: f32, snap: &Snapshot) {
        self.open_sheet(sheet, title, snap);
        (self.facts.gallery_scroll, self.gallery_to) = (scroll, scroll);
        if sheet == Sheet::Worlds {
            let layout = self.stage.host.menu.layout;
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.open_panel(layout);
            }
        }
    }

    /// Enzo: the wheel's keys show only while Alt is held.
    pub fn set_key_caps(&mut self, on: bool) {
        if self.key_caps != on {
            self.key_caps = on;
            for panel in self.list.iter_mut().filter(|p| p.zone.ring().is_some()) {
                panel.dirty = true;
            }
        }
    }

    /// Opens `sheet` on the sheet, with `title`.
    /// Drop pressed where no card can be dropped (batch 1129 D): while the avatar worn is not known yet, it says so; on one
    /// known without N4N0 (or with one from before the link card), the way to add it opens: Unity projects in Orbiters' window,
    /// where Add N4N0 puts it on the avatar. Nothing is marked copied (F3).
    fn drop_refused(&mut self, snap: &Snapshot) {
        self.drop_sent = None;
        let why = panels::DropWhy::of_status(false, &snap.n4n0);
        let host = &mut self.stage.host;
        if why.greyed() {
            self.backend.show_page("projects");
            host.menu.notice = Some(mark("Opened on the computer").into());
        } else {
            host.menu.notice = Some(why.says().to_string());
        }
        // Said in the caption too, on every page that has a Drop (batch 1213: All tools' Drop link had no line of its own).
        self.drop_said(tr(DROP_TITLE), why.says());
    }

    /// Play on hand player (batch 1214, updated b1219): disabled when the worn avatar lacks N4N0's hand player (or is not yet
    /// confirmed); in VR (`self.worlds_here`) it plays strictly on the avatar's hand screen and NEVER falls back to the desktop window.
    fn play_on_hand_player(&mut self, snap: &Snapshot, video_id: &str, title: &str) {
        let why = crate::hand_player::PlayerWhy::of_snapshot(snap);
        if why.greyed() {
            // Disabled: never route to the desktop window or Unity projects when the avatar cannot play on hand player.
            return;
        }
        if self.worlds_here {
            if snap.n4n0.player && crate::hand_player::SUPPORTED {
                // In a headset, on an avatar with the hand player: it plays over the avatar's screen. Pressed again on what plays, it closes.
                if snap.n4n0.hand.as_ref().is_some_and(|h| h.video == video_id) {
                    self.hand_close_asked = true;
                    self.drop_said(tr("Hand player"), tr("Closed."));
                } else {
                    self.hand_asked = Some((video_id.to_string(), title.to_string()));
                    self.drop_said(tr("Play on hand player"), tr(crate::hand_player::place::OPENING));
                }
            }
        } else if crate::hand_player::SUPPORTED {
            self.backend.show_page(&crate::hand_player::page_asking(video_id, title));
            self.drop_said(tr("Play on hand player"), tr("Playing in Orbiters' window."));
        }
    }

    /// What a Drop in world came to, in the caption for a while.
    fn drop_said(&mut self, title: &str, line: &str) {
        self.facts.note = Some((title.to_string(), line.to_string()));
        self.note.until = Some(Instant::now() + NOTE_FOR);
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
    }

    /// Before a card is asked of the avatar: Orbiters' own OSC off, or VRChat known to be stopped, nothing can reach it, and that is said instead.
    /// Whatever an earlier Drop was waiting for is no longer followed: this press is what the caption answers.
    fn drop_blocked(&mut self, snap: &Snapshot) -> bool {
        if snap.osc.enabled && snap.vrchat.running {
            return false;
        }
        self.drop_sent = None;
        if !snap.osc.enabled {
            self.drop_said(tr("OSC is off in Orbiters"), tr("Turn on OSC in Orbiters' Settings to drop cards in the world."));
        } else {
            self.drop_said(tr("No card came out"), tr("VRChat is not running."));
        }
        true
    }

    /// A card was asked of the avatar's N4N0 for `link`: what comes of it is said ([`Panels::follow_drop`]). Only a card put out after this press
    /// answers it, never the one already out.
    fn drop_asked(&mut self, link: String, snap: &Snapshot) {
        let after = snap.n4n0.card.as_ref().map_or(0, |card| card.serial);
        self.drop_sent = Some(DropSent { link, at: Instant::now(), after });
    }

    /// What became of the card asked for: out, out where VRChat may not see it (its OSC sends nothing), or none came out in time. Batch 1213 (Enzo: "I clicked the
    /// 'drop in world' button [...] and nothing happened"): Drop never ends in silence.
    /// Said only as far as it went (CT5): the card put out by this Drop (a later one than the card out at the press, with its link) and sent to
    /// VRChat; "in the world" only while VRChat is heard from now, else that VRChat sends nothing. VRChat does not answer an avatar parameter set
    /// over OSC, so nothing better than its recent traffic is known.
    fn follow_drop(&mut self, snap: &Snapshot, now: Instant) {
        let Some(DropSent { link, at, after }) = self.drop_sent.as_ref() else { return };
        if snap.n4n0.card.as_ref().is_some_and(|card| card.link == *link && card.serial > *after && card.out_sent) {
            self.drop_sent = None;
            if !snap.osc.heard_lately {
                self.drop_said(tr("The card is out, but VRChat sends nothing"), tr("If it does not show, turn on OSC in VRChat: Action Menu, Options, OSC."));
            } else {
                self.drop_said(tr("Dropped in the world"), tr("Grab the card to copy its link."));
            }
        } else if now.saturating_duration_since(*at) >= DROP_WAIT {
            self.drop_sent = None;
            self.drop_said(tr("No card came out"), tr("The avatar's N4N0 did not take it. Try again in a moment."));
        }
    }



    /// What the caption says with nothing pointed at.
    pub fn set_hint(&mut self, hint: Option<(&'static str, &'static str)>) {
        if self.facts.hint != hint {
            self.facts.hint = hint;
            self.caption_dirty();
        }
    }

    fn caption_dirty(&mut self) {
        for panel in &mut self.list {
            // A sheet's head says it too.
            if panel.zone.passes_clicks() || panel.zone == Zone::SheetBack {
                panel.dirty = true;
            }
        }
    }

    /// Every part painted again, in a look that changed. Those kept from menus that closed are of the look before: they go, and are made anew when asked for.
    /// The sheets painted again, and nothing else: their ground changed under them (a frame of the background's opening, Best look). What the sheet
    /// painted keeps its text and its pictures; the frame's new picture repaints the tiles that read it ([`orbiters_ui::software::Software::set_textures`]).
    ///
    /// The page asked of the worker stays the one wanted: the sheet's opening (its epoch) is the same, and a picture the worker finishes over the frame
    /// before is shown while the next is painted. A new epoch at each frame (60 a second) threw away every page the worker finished during an opening,
    /// and in a headset whose pages the worker paints a page opened then showed nothing new until the opening was over (review of nightly.64, R3).
    fn paint_sheets_again(&mut self) {
        self.stage.sheet_picture = None;
        self.stage.retired.append(&mut self.stage.cache);
        if self.stage.retired.len() > 16 { self.stage.retired.drain(..self.stage.retired.len() - 16); }
        self.stage.restore = false;
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack).chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
        self.stage.host.dirty = true;
    }

    fn paint_all_again(&mut self) {
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.retired.append(&mut self.stage.cache);
        // Each paint accepts at most one new frame; each follow retires one. The cap also
        // bounds callers that invalidate repeatedly without taking normal input turns.
        if self.stage.retired.len() > 16 { self.stage.retired.drain(..self.stage.retired.len() - 16); }
        self.stage.restore = false;
        if !self.rested.is_empty() {
            self.rested.clear();
            self.some_went = true;
        }
        let renew_shell_ctx = self
            .list
            .iter()
            .filter(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack))
            .any(|p| p.again)
            && self
                .list
                .iter()
                .filter(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack))
                .all(|p| p.again);
        if renew_shell_ctx {
            self.shell_ctx = None;
        }
        let sharp = self.effective_sharp();
        if let Some(place) = self.takeover_place {
            self.size_stage(&place);
        }
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if !panel.fits(&panel.placed, sharp) {
                let uses_shell = !matches!(panel.zone, Zone::Takeover | Zone::SheetBack);
                let mut fresh = if uses_shell {
                    let shared = self.shell_ctx.get_or_insert_with(super::SharedCtx::new).clone();
                    Panel::new_with_shared(panel.placed, sharp, 0, false, Some(shared))
                } else {
                    Panel::new(panel.placed, sharp, 0, false)
                };
                fresh.shown = panel.shown;
                fresh.pictures = std::mem::take(&mut panel.pictures);
                *panel = fresh;
                continue;
            }
            // One kept from an earlier opening and not painted in this one yet drew its text in the look before: its interface anew, as it was when every opening made
            // its parts (a look or a language chosen in the app's window while the menus were closed).
            if panel.again {
                if !matches!(panel.zone, Zone::Takeover | Zone::SheetBack) {
                    let shared = self.shell_ctx.get_or_insert_with(super::SharedCtx::new).clone();
                    panel.renew_with(Some(shared));
                } else {
                    panel.renew();
                }
            }
            panel.dirty = true;
            panel.canvas.invalidate();
        }
        self.stage.canvas.invalidate();
        self.stage.host.dirty = true;
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.repaint();
        }
    }

    /// `colour` from the bar, as the colour of the look chosen, for now.
    fn show_hue(&mut self, colour: [u8; 3]) {
        let mut orbit = self.facts.orbit;
        if self.facts.sheet == Some(Sheet::Closing) {
            // The fire's: this page alone shows it.
            self.facts.orbit.closing_color = colour;
            self.hue_held = Some((colour, Instant::now()));
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
            return;
        }
        if orbit.theme == MenuLook::Retro {
            orbit.retro_color = colour;
        } else {
            orbit.accent = colour;
        }
        self.facts.orbit = orbit;
        panels::set_style(&orbit);
        self.hue_held = Some((colour, Instant::now()));
        self.paint_all_again();
    }

}

impl Stage {
    /// What the canvas painted, to the page on the sheet.
    fn canvas_to(&mut self, panel: &mut Panel, show: &mut impl FnMut(&Panel, [u32; 4])) {
        let phase = Instant::now();
        // MenuHost and Worlds track their own next paint. This request was consumed even
        // when their canvas found no pixel damage; an outer dirty bit must not stay stuck.
        panel.dirty = false;
        // A page kept from an earlier opening is handed over whole the first time, as a new one is.
        let [w, h] = panel.px;
        let changed = if std::mem::take(&mut panel.again) { Some([0, 0, w, h]) } else { self.canvas.damage() };
        if changed.is_none() {
            panels::forget_pictures();
        }
        if let Some(changed) = changed {
            let pixels = self.canvas.pixels();
            panel.shown_pixels = None;
            panel.out.resize(w as usize * h as usize * 4, 0);
            for y in changed[1]..changed[3].min(h) {
                let (a, b) = ((y * w + changed[0]) as usize * 4, (y * w + changed[2].min(w)) as usize * 4);
                panel.out[a..b].copy_from_slice(&pixels[a..b]);
            }
            let zoom = panel.px[0] as f32 / panel.logical.x;
            panels::finish_picture(&mut panel.out, pixels, panel.px, zoom, changed);
            // Its corners are its sheet's, whatever drew it.
            panels::cut_page_corners(&mut panel.out, panel.px, changed);
            panel.painted = true;
            super::record_phase(3, phase.elapsed());
            show(panel, changed);
        }
    }
}

/// A part's picture and controls as SteamVR last took them.
struct Shown {
    pixels: Option<page_painter::Pixels>,
    items: Vec<Item>,
    mask: Option<std::sync::Arc<Vec<u8>>>,
    painted: bool,
    /// The facts its controls act on (indexed actions name what they press from these).
    displayed: Option<std::sync::Arc<Facts>>,
}

/// How long a part whose picture SteamVR did not take waits before it is handed over again.
const PRESENT_RETRY: Duration = Duration::from_secs(1);

impl Panel {
    /// The picture just handed over was not shown (no overlay for it yet, or SteamVR refused it): the last one taken and its
    /// controls are put back, and the new one is handed over again a moment later.
    fn not_presented(&mut self, now: Instant) {
        if let Some(shown) = self.acknowledged.take() {
            self.shown_pixels = shown.pixels;
            self.shown_rows = None;
            self.items = shown.items;
            self.mask = shown.mask;
            self.painted = shown.painted;
            self.displayed = shown.displayed;
            self.hover = self.pointer.and_then(|p| panels::hit(&self.items, p));
        }
        self.holds = 0;
        self.retry_at = Some(now + PRESENT_RETRY);
    }
}

impl Panels {
    /// The parts in `zones` were not shown by the turn's presenter ([`Panel::not_presented`]).
    pub fn not_presented(&mut self, zones: &[Zone]) {
        let now = Instant::now();
        for panel in self.list.iter_mut().filter(|p| zones.contains(&p.zone)) {
            panel.not_presented(now);
        }
    }
}

/// A strip of the sheet's picture no taller than this is compared with what a part shows before it is handed over ([`Panels::publish_page`]): two of
/// the painter's tiles.
const COMPARED_ROWS: u32 = 64;

/// Whether a part's new picture is the very one already shown on it (the same pixels, handed back unchanged).
fn same_picture(painted: bool, shown: Option<&page_painter::Pixels>, new: &page_painter::Pixels) -> bool {
    painted && shown.is_some_and(|p| std::sync::Arc::ptr_eq(p, new))
}

impl Drop for Panels {
    fn drop(&mut self) {
        if let Some((session, _)) = self.video_last_shown.take() { self.backend.video_indicator(session, 0); }
        self.stop_talking();
        self.cancel();
        if self.reported.is_some_and(|r| r.0) {
            self.backend.n4n0(N4n0Command::MenuState { open: false, dictation: false, keyboard: false, called: false });
        }
    }
}

impl Panels {
    /// N4N0's assistant on or off: as just switched here for a moment, else as the settings say.
    fn assistant_now(&self, snap: &Snapshot) -> bool {
        self.assistant_held.filter(|(on, at)| *on != snap.settings.n4n0.assistant && at.elapsed() < ASSISTANT_HELD_FOR).map_or(snap.settings.n4n0.assistant, |(on, _)| on)
    }

    /// Switches N4N0's assistant (the setting of Settings › N4N0) through N4N0, which stops at once what it was doing when it goes
    /// off: listening, the microphone, an answer under way.
    fn switch_assistant(&mut self, on: bool) {
        self.assistant_held = Some((on, Instant::now()));
        self.facts.assistant_off = !on;
        if !on {
            self.facts.talk = panels::TalkNow::AssistantOff;
        }
        self.backend.n4n0(N4n0Command::Assistant { on });
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
    }

    /// "Keep my pose" on or off: as just switched here, else as the settings say.
    fn keep_pose_now(&self, snap: &Snapshot) -> bool {
        self.keep_pose_held
            .filter(|(on, at)| *on != snap.settings.n4n0.keep_pose() && at.elapsed() < ASSISTANT_HELD_FOR)
            .map_or(snap.settings.n4n0.keep_pose(), |(on, _)| on)
    }

    /// Flips `n4n0.carry_pose` in settings, immediately updating the Avatar state sheet and syncing with Settings.
    fn switch_keep_pose(&mut self, on: bool) {
        self.keep_pose_held = Some((on, Instant::now()));
        self.facts.keep_pose = on;
        self.stage.host.dirty = true;
        self.backend.patch_settings(serde_json::json!({ "n4n0": { "carry_pose": on } }));
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
    }
}

/// How long a switch of the assistant shows before the settings must say the same.
const ASSISTANT_HELD_FOR: Duration = Duration::from_secs(3);

/// Where talking with N4N0 stands, and why it cannot when it cannot.

/// [`talk_log_rows`], for the screenshot harness's made-up logs.
pub fn talk_log_rows_for_shots(log: &[orbiters_n4n0_core::intents::LogEntry], now_ms: u64) -> Vec<panels::TalkLogRow> {
    talk_log_rows(log, now_ms)
}

/// The action log as Ask N4N0's page lists it (REQUEST20 6): the newest first, each line's words ready.
fn talk_log_rows(log: &[orbiters_n4n0_core::intents::LogEntry], now_ms: u64) -> Vec<panels::TalkLogRow> {
    use orbiters_n4n0_core::intents::{outcome_says, Outcome, Risk, Via};
    log.iter()
        .rev()
        .map(|e| {
            let minutes = now_ms.saturating_sub(e.at_ms) / 60_000;
            let when = if minutes == 0 { tr("just now").to_string() } else { orbiters_i18n::tr!("{minutes} min ago", minutes = minutes) };
            let mut detail = vec![when];
            if e.via == Via::Quick {
                detail.push(tr("understood offline").to_string());
            }
            if matches!(e.risk, Risk::Confirm | Risk::Ask) {
                detail.push(tr("needs your yes each time").to_string());
            }
            if let Some(why) = &e.why {
                detail.push(why.clone());
            }
            let tone = match e.outcome {
                Outcome::Done => panels::TalkTone::Done,
                Outcome::Asked | Outcome::Offered => panels::TalkTone::Waiting,
                Outcome::Refused | Outcome::Failed => panels::TalkTone::Wrong,
                Outcome::Declined => panels::TalkTone::Declined,
            };
            panels::TalkLogRow { said: e.said.clone(), outcome: outcome_says(e.outcome).to_string(), detail: detail.join(" · "), tone }
        })
        .collect()
}

fn talk_now(snap: &Snapshot) -> panels::TalkNow {
    use orbiters_n4n0::status::{Hearing, VoiceReadiness};
    let voice = &snap.n4n0.voice;
    // What stops it is said first, before a word (F23): the runtime checks the same before it opens the microphone.
    match voice.readiness {
        VoiceReadiness::SignIn => return panels::TalkNow::SignIn,
        VoiceReadiness::SigningIn => return panels::TalkNow::Off(mark("Signing in to Orbiters…")),
        VoiceReadiness::AssistantOff => return panels::TalkNow::Off(mark("Turn on N4N0's assistant in Orbiters")),
        VoiceReadiness::ModelsDownloading => return panels::TalkNow::Off(mark("Its speech models are downloading")),
        VoiceReadiness::ModelsMissing => return panels::TalkNow::Off(mark("Install its speech in Orbiters, N4N0")),
        VoiceReadiness::MicrophoneProblem => return panels::TalkNow::Failed,
        VoiceReadiness::Ready => {}
    }
    let level = (voice.level * 20.0).round() / 20.0;
    if snap.n4n0.listening {
        return match voice.hearing() {
            // Asked to listen is not listening yet (batch 1235).
            Hearing::Starting => panels::TalkNow::GettingReady(STARTING_TO_HEAR),
            Hearing::Opening => panels::TalkNow::GettingReady(OPENING_MICROPHONE),
            Hearing::Silent => panels::TalkNow::Silent,
            // Hands-free and nobody talking yet: waiting for the person; else it hears them.
            Hearing::Open if voice.automatic && !voice.speech => panels::TalkNow::Waiting,
            Hearing::Open => panels::TalkNow::Listening(level),
        };
    }
    if voice.finalizing {
        return if voice.recognizer_loaded { panels::TalkNow::Finalizing } else { panels::TalkNow::Loading };
    }
    if snap.n4n0.thinking {
        return panels::TalkNow::Thinking;
    }
    if voice.automatic && voice.ask_open {
        // Hands-free holds its ears while N4N0 answers aloud or an approval waits, then listens again.
        if voice.output_playing || !snap.n4n0.confirmations.is_empty() {
            return panels::TalkNow::Paused;
        }
        return panels::TalkNow::GettingReady(if voice.running { OPENING_MICROPHONE } else { STARTING_TO_HEAR });
    }
    if voice.silent.is_some() {
        return panels::TalkNow::Unheard;
    }
    panels::TalkNow::Ready
}

/// What N4N0 waits for before it hears.
pub(crate) const STARTING_TO_HEAR: &str = mark("Its hearing is starting");
pub(crate) const OPENING_MICROPHONE: &str = mark("Opening the microphone");

/// What N4N0 does while it is asked to listen, in a few words: never "Listening" before it hears.
pub(crate) fn hearing_words(voice: &orbiters_n4n0::status::VoiceStatus) -> String {
    use orbiters_n4n0::status::Hearing;
    match voice.hearing() {
        Hearing::Starting | Hearing::Opening => tr("Getting ready").to_string(),
        Hearing::Silent => tr!("N4N0 hears nothing from {microphone}", microphone = voice.silent.as_deref().unwrap_or_default()),
        Hearing::Open => tr("Listening").to_string(),
    }
}

/// What must be said with no menu up: a 3D picture under way or waiting, or what stopped one. With VRChat's camera open on the desktop no menu can be.
fn away_words(snap: &Snapshot, note: &Option<(String, String)>, mode: Option<orbiters_n4n0_core::menu::PhotoMode>) -> Option<(String, String)> {
    if let Some(seconds) = snap.n4n0.photo_countdown {
        return Some(panels::countdown_words(seconds, mode));
    }
    if snap.capture.photo_3d && !matches!(snap.capture.state, CaptureState::Idle) {
        return Some(panels::flying_words(mode));
    }
    // N4N0 listening or thinking, at a glance (batch 1228 N3).
    if snap.settings.n4n0.enabled && snap.settings.n4n0.assistant {
        if snap.n4n0.listening {
            return Some(("N4N0".to_string(), hearing_words(&snap.n4n0.voice)));
        }
        if snap.n4n0.voice.finalizing || (snap.n4n0.thinking && snap.n4n0.panel.is_none()) {
            return Some(("N4N0".to_string(), tr("Thinking").to_string()));
        }
    }
    note.clone().or_else(|| snap.n4n0.photo_wait.map(|wait| panels::wait_words(wait, mode, tr("R, then 6, calls it off")))).or_else(|| snap.n4n0.panel.clone().map(|said| ("N4N0".to_string(), said)))
}

/// What the end of a flight says: what stopped it, or, once `saved`, what is wrong with it; nothing saved, why, as far as is known; else with how far the person went during it, when that shows in a picture of people (Enzo 2026-12-03: "you moved N cm: retake?").
pub(crate) fn flight_words(error: Option<&str>, saved: bool, no_strip: Option<crate::state::NoStrip>, moved: Option<pose_timer::Moved>) -> (String, String) {
    match (error, moved.filter(pose_timer::Moved::said)) {
        (Some(error), _) if saved => (tr("3D picture saved").into(), error.to_string()),
        (Some(error), _) => (tr("The 3D picture stopped").into(), error.to_string()),
        (None, _) if !saved => (tr("The 3D picture stopped").into(), no_strip.map(|why| why.note().to_string()).unwrap_or_default()),
        (None, Some(moved)) => (
            if moved.most_m >= pose_timer::MOVED_SAID_M { tr!("3D picture saved, but you moved {cm} cm", cm = moved.cm()) } else { tr("3D picture saved, but you moved").into() },
            tr("You may look blurred in it. To take it again, press 3D of people again.").into(),
        ),
        (None, None) => (tr("3D picture saved").into(), tr("It is in your captures. Orbiters makes it 3D next.").into()),
    }
}

/// Who may join an instance, in words that cannot be taken for the row's Invite me.
fn access_words(kind: &str) -> &str {
    match kind {
        "Invite" => tr("Invite only"), // i18n: not shown (the kind as the server names it, matched)
        other => tr_ctx("instance", other),
    }
}

/// When a capture was taken, as exactly as tells two of one place apart.
#[cfg(test)]
thread_local! { static OFFSET_QUERIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
fn query_local_offset() -> Option<time::UtcOffset> {
    #[cfg(test)] OFFSET_QUERIES.with(|n| n.set(n.get() + 1));
    time::UtcOffset::current_local_offset().ok()
}
fn local_offset() -> time::UtcOffset {
    use std::sync::{atomic::{AtomicI32, Ordering}, OnceLock};
    static OFFSET: OnceLock<std::sync::Arc<AtomicI32>> = OnceLock::new();
    let offset = OFFSET.get_or_init(|| {
        let value = std::sync::Arc::new(AtomicI32::new(query_local_offset().unwrap_or(time::UtcOffset::UTC).whole_seconds()));
        let sampled = value.clone();
        std::thread::Builder::new().name("orbit-local-time".into()).spawn(move || loop {
            #[cfg(target_os = "macos")]
            std::thread::park_timeout(Duration::from_secs(60));
            #[cfg(not(target_os = "macos"))]
            std::thread::park_timeout(Duration::from_secs(1));
            if let Some(offset) = query_local_offset() { sampled.store(offset.whole_seconds(), Ordering::Relaxed); }
        }).expect("local-time sampler");
        value
    });
    time::UtcOffset::from_whole_seconds(offset.load(Ordering::Relaxed)).unwrap_or(time::UtcOffset::UTC)
}

#[cfg(test)]
mod review_date_clock {
    use super::*;
    #[test]
    fn review_visible_date_formatting_does_not_query_the_operating_system() {
        let _ = local_offset();
        let before = OFFSET_QUERIES.with(|n| n.get());
        for n in 0..6000 { std::hint::black_box(taken_when(1_750_000_000 - n * 86_400, 1_800_000_000)); }
        assert_eq!(OFFSET_QUERIES.with(|n| n.get()), before, "per-picture formatting queried the OS on input");
        let _ = query_local_offset();
        assert_eq!(OFFSET_QUERIES.with(|n| n.get()), before + 1, "the query counter exercises the real OS path");
    }
}

fn taken_when(at: u64, now: u64) -> String {
    // One form beside another: within the hour how long ago, else the day and time (round 12's judges read "13 h ago" beside "Fri 23:03").
    if now.saturating_sub(at) < 3_600 {
        return ago(now.saturating_sub(at));
    }
    let day = day_and_time(at, now);
    if now.saturating_sub(at) < 6 * 86_400 {
        return day;
    }
    let offset = local_offset();
    let Ok(then) = time::OffsetDateTime::from_unix_timestamp(at as i64) else { return day };
    let then = then.to_offset(offset);
    format!("{day}, {:02}:{:02}", then.hour(), then.minute())
}

/// The day of the month and its month: "31 Dec".
fn date_short(then: time::OffsetDateTime) -> String {
    const MONTHS: [&str; 12] = [mark("Jan"), mark("Feb"), mark("Mar"), mark("Apr"), mark("May"), mark("Jun"), mark("Jul"), mark("Aug"), mark("Sep"), mark("Oct"), mark("Nov"), mark("Dec")];
    tr!("{day} {month}", day = then.day(), month = tr_ctx("month", MONTHS[then.month() as usize - 1]))
}

fn weekday_short(then: time::OffsetDateTime) -> &'static str {
    const WEEKDAYS: [&str; 7] = [mark("Mon"), mark("Tue"), mark("Wed"), mark("Thu"), mark("Fri"), mark("Sat"), mark("Sun")];
    tr(WEEKDAYS[then.weekday().number_days_from_monday() as usize])
}

/// A day with its weekday: "Thu 31 Dec".
fn day_short(at: u64) -> String {
    let Ok(then) = time::OffsetDateTime::from_unix_timestamp(at as i64) else { return String::new() };
    let then = then.to_offset(local_offset());
    tr!("{weekday} {date}", weekday = weekday_short(then), date = date_short(then))
}

/// When a visit was, so that two are told apart: the day and time this week, the date before that.
fn day_and_time(at: u64, now: u64) -> String {
    let Ok(then) = time::OffsetDateTime::from_unix_timestamp(at as i64) else { return String::new() };
    let then = then.to_offset(local_offset());
    if now.saturating_sub(at) >= 6 * 86_400 {
        return date_short(then);
    }
    tr!("{weekday} {time}", weekday = weekday_short(then), time = format!("{:02}:{:02}", then.hour(), then.minute()))
}

/// Where the person was, as the Instances sheet shows it: a row for each world, its last time first. `rows` come the newest first.
/// A world's star on the Instances sheet, as the VRChat account signed in here has its favorites (none without one).
/// Where the status and usage pills float over a page whose head is `back` ([`panels::corner_place`]): placed from the head, as the way back is, so they go
/// wherever it goes, moved or of another size.
pub(super) fn corner_placed(facts: &Facts, back: Placed) -> Option<Placed> {
    let at = panels::corner_place(facts, back.logical().x)?;
    let raw = egui::Rect::from_min_size(back.rect.min + at.min.to_vec2() * back.unit, at.size() * back.unit);
    let rect = if back.center != egui::pos2(0.0, 0.0) {
        // Whole pixels on screen (as `zones::place_in` does), so the layered window's integer origin and size
        // match `placed.rect` for hit testing even when SteamVR is also running.
        egui::Rect::from_min_max(raw.min.round(), raw.max.round())
    } else {
        raw
    };
    Some(Placed { zone: Zone::SheetCorner, rect, center: back.center, unit: back.unit })
}

/// The name a page of N4N0's menu has on the sheet, as [`Panels::open_page`] opens it.
fn page_title(target: Target) -> &'static str {
    match target {
        Target::YouTube => "YouTube",
        Target::Music => mark("Now playing"),
        Target::History => mark("Your captures"),
        Target::Call => mark("Call"),
        Target::States => mark("Avatar state"),
        Target::Light => mark("Light"),
        Target::Tracking => crate::vr_space::TITLE,
        Target::Microphones => mark("Your microphones"),
        Target::WorldFeedback => mark("World feedback"),
        Target::Qr => mark("QR code"),
        Target::Suggest => mark("Suggest"),
        Target::Instances => mark("Instances"),
        _ => "",
    }
}

/// The page of N4N0's menu a sheet of that name shows, for the way back to it ([`Panels::reopens_now`]).
fn page_target(title: &str) -> Option<Target> {
    const PAGES: [Target; 12] = [
        Target::YouTube, Target::Music, Target::History, Target::Call, Target::States, Target::Light, Target::Tracking, Target::Microphones,
        Target::WorldFeedback, Target::Qr, Target::Suggest, Target::Instances,
    ];
    PAGES.into_iter().find(|t| page_title(*t) == title)
}

fn visit_star(snap: &Snapshot, world: &str) -> panels::VisitStar {
    use crate::controller::world_favorites::Star;
    let Some(user) = snap.vrchat_login.changing_user().map(|u| u.id.as_str()) else { return panels::VisitStar::None };
    let favorites = &snap.world_favorites;
    match favorites.star(Some(user), world) {
        Star::On { name, .. } => panels::VisitStar::On(name),
        Star::Off => panels::VisitStar::Off,
        Star::Busy => panels::VisitStar::Busy,
        Star::Unknown => panels::VisitStar::Unknown(favorites.failed.clone().filter(|_| favorites.user.as_deref() == Some(user))),
    }
}

/// The picture of the world `id` is `now`, asked anew every turn it is on screen: that keeps it among the ones last used, and a number kept
/// from before is of a texture that may have gone since (more pictures were looked at than are kept), which draws as nothing (batch 1233).
/// Whether it changed.
fn picture_now(pictures: &mut HashMap<String, egui::TextureId>, id: &str, now: Option<egui::TextureId>) -> bool {
    match now {
        Some(picture) => pictures.insert(id.to_string(), picture) != Some(picture),
        None => pictures.remove(id).is_some(),
    }
}

/// Where the person was: a row for each world, the last time first.
fn visited_worlds(rows: &[orbiters_n4n0_core::menu::InstanceRow], now: u64, pictures: &HashMap<String, egui::TextureId>, here: Option<&str>, star: &dyn Fn(&str) -> panels::VisitStar) -> Vec<panels::WorldVisit> {
    let mut worlds: Vec<panels::WorldVisit> = Vec::new();
    for row in rows {
        let id = row.location.split(':').next().unwrap_or_default();
        let when = ago(now.saturating_sub(row.at));
        match worlds.iter_mut().find(|w| w.world_id == id) {
            Some(world) => world.earlier.push((row.location.clone(), day_and_time(row.at, now))),
            None => {
                let region = row.region().map_or(String::new(), |r| format!(" \u{b7} {r}"));
                worlds.push(panels::WorldVisit {
                    world_id: id.to_string(),
                    name: if row.world.is_empty() { tr("A world").to_string() } else { row.world.clone() },
                    line: format!("{when}{region} \u{b7} {}", access_words(row.kind())),
                    location: row.location.clone(),
                    here: here == Some(row.location.as_str()),
                    earlier: Vec::new(),
                    picture: pictures.get(id).copied(),
                    star: star(id),
                });
            }
        }
    }
    worlds
}

/// How long a place asked for in what plays is shown over what the app says, which is read once a second.
const MEDIA_CATCHES_UP: Duration = Duration::from_millis(2500);

/// How often the stick turns a page, held.
const STICK_PAGES_EVERY: Duration = Duration::from_millis(420);

/// What a trackpad's points count for a picture's zoom, as a notch of a wheel, in the page's units (40 of the menu's, as before they were the page's).
const PRECISE_PER_NOTCH: f32 = 40.0 * 1024.0 / 704.0;

/// A press on a sheet's list: every page's list's ([`list_scroll::Drag`]), Worlds' own too.
type Drag = list_scroll::Drag<Action>;

/// The list a sheet's trackpad scrolls, by its name for `vr-test.log`: none on a page with no list.
fn list_surface(sheet: Sheet) -> Option<Surface> {
    let surface = match sheet {
        Sheet::Pictures => Surface::Pictures,
        Sheet::Instances => Surface::Instances,
        Sheet::Results => Surface::Results,
        Sheet::VideoHistory => Surface::VideoHistory,
        Sheet::AvatarGun => Surface::AvatarGun,
        Sheet::PublicAvatars => Surface::PublicAvatars,
        Sheet::Social => Surface::Talk,
        Sheet::All => Surface::Tools,
        _ => return None,
    };
    (sheet == Sheet::All || panels::scrolls(sheet)).then_some(surface)
}

/// How long what stopped a 3D picture stays said.
const NOTE_FOR: Duration = Duration::from_secs(8);

/// A video asked for is refused within this: a start waits up to 10 s to be shown, then for its first frame.
const VIDEO_ASKED_FOR: Duration = Duration::from_secs(30);

/// Says what stopped a 3D picture when the service says so, which comes numbered: the press itself shows nothing happening, and this is why.
#[derive(Debug, Default)]
struct PictureNote {
    seen: Option<u32>,
    until: Option<Instant>,
}

impl PictureNote {
    /// What the note becomes now, when that changes. A note from before these panels came up is old news.
    fn follow(&mut self, said: &Option<(u32, String)>, now: Instant) -> Option<Option<(String, String)>> {
        let number = said.as_ref().map_or(0, |(n, _)| *n);
        let first = self.seen.is_none();
        if self.seen != Some(number) {
            self.seen = Some(number);
            if let (false, Some((_, text))) = (first, said) {
                self.until = Some(now + NOTE_FOR);
                return Some(Some(note_words(text)));
            }
        }
        if self.until.is_some_and(|until| now >= until) {
            self.until = None;
            return Some(None);
        }
        None
    }
}

/// The note in the caption's two lines. VRChat's camera closed is the common one, and has a way out.
fn note_words(text: &str) -> (String, String) {
    if text == orbiters_n4n0::platform::CAMERA_CLOSED {
        (tr("Open VRChat's camera first").into(), tr("Quick Menu, the camera icon, Stream Camera. Then press this again.").into())
    } else {
        (tr("3D picture").into(), tr(text).to_string())
    }
}

#[cfg(test)]
mod flows;

/// Runs the test `name` again alone in a test process of its own, and says whether the caller is that process (then it does
/// its work) or the one that started it (the child passed: nothing more to do). For what is one per process and that other
/// tests' code takes too, such as the mouse's raw-input registration (batch 1214).
#[cfg(test)]
pub(crate) fn alone_in_a_process(name: &str) -> bool {
    const CHILD: &str = "ORBITERS_ALONE_TEST";
    if std::env::var_os(CHILD).is_some_and(|v| v == name) {
        return true;
    }
    // Its output goes to a file, and its end is waited for with a hang guard: a child that never ends fails this test with
    // what it had said, instead of keeping the whole test run waiting without a word (batch 1230's release gate: 5400 s).
    let log = std::env::temp_dir().join(format!("orbiters-alone-{}-{}.log", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
    let file = std::fs::File::create(&log).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(CHILD, name)
        .stdin(std::process::Stdio::null())
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > std::time::Duration::from_secs(600) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let Some(status) = status else { panic!("{name} alone in its process did not end in 600 s; it said:\n{said}") };
    assert!(status.success(), "{name} alone in its process failed:\n{said}");
    assert!(said.contains("1 passed"), "{name} did not run in its process:\n{said}");
    false
}


fn gun_chosen(snap: &Snapshot) -> Option<(String, String)> {
    snap.settings.avatar_gun.loaded.as_ref().map(|c| (c.id.clone(), c.thumbnail.clone()))
}

/// The avatar gun's avatars in view and the one loaded, or Public Avatars' in view and the one picked: their VRChat pictures into `facts`,
/// kept on this computer (the folder the window keeps them in) or read through the service, by the page's own set of pictures, on a
/// screen's page and a headset's alike. `textures` and `now` are the page's (egui's clock on a screen, the overlay's on the worker's pages).
#[allow(clippy::too_many_arguments)]
fn avatar_pictures_into(
    facts: &mut Facts,
    sheet: Sheet,
    gun_pictures: &mut Option<crate::worlds::Pictures>,
    avatar_pictures: &mut Option<crate::worlds::Pictures>,
    widget_pictures: &mut Option<crate::worlds::Pictures>,
    backend: &Ctl,
    // The avatar the gun holds as the settings say (its address and picture), for when its tile is not in view.
    gun_chosen: Option<(String, String)>,
    ctx: &egui::Context,
    textures: &crate::overlay::PaintTextures,
    now: f64,
) {
    let set = match sheet {
        Sheet::AvatarGun => gun_pictures,
        Sheet::PublicAvatars => avatar_pictures,
        Sheet::All if facts.widgets.is_some() => widget_pictures,
        _ => return,
    };
    let pictures = set.get_or_insert_with(|| crate::worlds::Pictures::with_backend(ctx, Some(backend.clone())).within(super::PICTURES_HOLD));
    let scroll = facts.gallery_scroll;
    if sheet == Sheet::All {
        facts.widget_pictures = widgets::pictures(facts.widgets.as_deref(), |picture| pictures.get_at(textures, now, picture).map(|t| t.id()));
        return;
    }
    if sheet == Sheet::AvatarGun {
        let gun = &mut facts.avatar_gun;
        let Some(scope) = gun.scope.clone() else { return };
        let mut picture = |id: &str, url: &str| (!url.is_empty()).then(|| pictures.get_at(textures, now, &crate::worlds::Picture::Avatar { scope: scope.clone(), avatar_id: id.to_string(), url: url.to_string() }).map(|t| t.id())).flatten();
        for i in panels::avatar_gun_sheet::shown(gun, scroll) {
            let (id, url) = (gun.tiles[i].id.clone(), gun.tiles[i].url.clone());
            gun.tiles[i].picture = picture(&id, &url);
        }
        if let (Some(loaded), Some(chosen)) = (gun.loaded.as_mut(), gun_chosen) {
            let shown = gun.tiles.iter().find(|t| t.loaded).map(|t| (t.id.clone(), t.url.clone())).unwrap_or(chosen);
            loaded.1 = picture(&shown.0, &shown.1);
        }
        return;
    }
    let f = &mut facts.public_avatars;
    let Some(scope) = f.scope.clone() else { return };
    let mut picture = |id: &str, url: &str| (!url.is_empty()).then(|| pictures.get_at(textures, now, &crate::worlds::Picture::Avatar { scope: scope.clone(), avatar_id: id.to_string(), url: url.to_string() }).map(|t| t.id())).flatten();
    if !f.keys {
        for i in panels::public_avatars_sheet::shown(f, scroll) {
            let (id, url) = (f.tiles[i].avatar.id.clone(), f.tiles[i].avatar.thumbnail.clone());
            f.tiles[i].picture = picture(&id, &url);
        }
    }
    if let Some((a, _, pic)) = f.selected.as_mut() {
        *pic = picture(&a.id, &a.thumbnail);
    }
}

fn social_faces(
    faces: &mut Option<faces::Faces>,
    backend: &Ctl,
    scope: Option<&crate::controller::vrchat_data::Scope>,
    pictures: &mut HashMap<String, TextureHandle>,
    load: &dyn Fn(String, ColorImage) -> TextureHandle,
    social: &mut panels::SocialFacts,
    sheet: bool,
    wing: bool,
    tile: bool,
) {
    let faces = faces.get_or_insert_with(|| faces::Faces::new(Some(backend.clone())));
    let mut ready = Vec::new();
    let mut shown: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (key, (url, user)) in panels::social_sheet::faces_wanted(social, sheet, wing, tile) {
        let Some((version, image)) = faces.want(scope, &user, &url) else { continue };
        let name = format!("face {user} {version}"); // i18n: not shown (a key of the picture cache)
        if !pictures.contains_key(&name) {
            let before = format!("face {user} "); // i18n: not shown (a key of the picture cache)
            pictures.retain(|k, _| !k.starts_with(&before));
            pictures.insert(name.clone(), load(name.clone(), (*image).clone()));
        }
        let size = image.size;
        if let Some(texture) = pictures.get(&name) {
            ready.push((key, texture.id(), size));
        }
        shown.insert(name);
    }
    // Only the faces near the view are asked for (round 5: the whole friends list scrolls by): the part's textures of the others go
    // once they far outnumber them, and come back from the loader's kept pictures if scrolled to again.
    if pictures.len() > shown.len() * 2 + 64 {
        pictures.retain(|k, _| !k.starts_with("face ") || shown.contains(k)); // i18n: not shown (a key of the picture cache)
    }
    social.pictures = ready;
}

/// The Windows GPU sheet, software fallback and page worker must paint the same controls their hit tests use.
fn draw_menu_sheet(p: &egui::Painter, view: &View<'_>, facts: &panels::Facts, retro: bool, hide_keyboard: bool, field_focused: bool) {
    if panels::states_sheet::on_states(view.menu) {
        panels::states_sheet::draw(p, view.menu, facts.states_locomotion.as_ref(), facts.keep_pose, facts.deleting_state.as_deref(), view.hover, view.pressed);
        return;
    }
    if retro {
        menu_retro::draw_for(p, egui::Pos2::ZERO, view, hide_keyboard);
    } else {
        panels::menu_page_for(p, view, hide_keyboard, field_focused);
    }
    panels::history_sheet::draw_on_menu(p, view.menu, hide_keyboard, &facts.history.rows, facts.history.copied, facts.video_cacher, view.hover, view.pressed);
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_extra;
