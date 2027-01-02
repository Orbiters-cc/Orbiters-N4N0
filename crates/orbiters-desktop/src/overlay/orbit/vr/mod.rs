//! The panels in VR: a SteamVR overlay each, on a plane riding the hand that opened VRChat's menu (Enzo, on 2026-11-07: its wheel "follows the rotation of the hand", and its Quick Menu "is
//! attached to the hand that opened it, the same way"), pointed at with the other hand's laser ([`super::super::floating::laser`]) with the pointing hand's trigger taken from VRChat
//! ([`super::block`]).
//!
//! VRChat exposes no direct Quick Menu switch. Sample the buttons independently of drawing and verify its tab row in the eye. VRChat's own
//! bindings (`VRChat_Data/StreamingAssets/SteamVR`) put its `Menu` action on B (Index), Y and B (Touch and most others) and the application menu button (Vive, WMR), a short press being the
//! Quick Menu and a held one the wheel (timed on SteamVR's own times of the press, [`ButtonRead`], against Settings' hold time). What else is known: VRChat's log
//! names its Main Menu's pages as they show ([`MenuButtons::main_menu_said`]), its setting "Hold Quick Menu for Action Menu" ([`vrchat_hold_opens_wheel`]),
//! and SteamVR says when the headset comes off. The picture check in [`super::qm_buttons`] corrects missed opens and closes:
//! - only one menu is open at a time, and each thing known to close one closes it here too (Enzo, 2026-11-07: "walking, opening another menu"): the Quick Menu goes with the walking stick,
//!   the other menu opening takes the first's place. Anything else that closes one leaves these out of step, as nothing says so: **the parts' close button says nothing is open** and puts that
//!   right at once, and so does a world change, or a long time with no press and no laser on them.
//! - where the menus are on the hand, and how large, can only be measured in a headset: [`Tune`] holds it, set by grabbing the parts and laying them on VRChat's menu ([`Tune::align`]).

use super::super::actions::Actions;
use super::super::fingers;
use super::super::floating::laser::{self, Lasers};
use super::super::floating::space::{self, Quad, V3};
use super::super::Presenter;
use super::block::{Block, HandNow, Stuck};
use super::zones::{self, Around, Placed, Zone};
use orbiters_core::settings::VrMotion;
use orbiters_i18n::mark;
use super::Panels;
use crate::backend::Ctl;
use super::camera_frames::{CameraWatch, Source};
use super::camera_track;
use crate::state::{OrbitStatus, Snapshot};
use egui::Pos2;
use orbiters_openvr::{self as vr, ControllerRole, Matrix34, Pose, Universe, MAX_DEVICES};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A press this long is the wheel's, shorter the Quick Menu's, unless Settings says otherwise ([`orbiters_core::settings::OrbitSettings::wheel_hold`]).
/// VRChat does not publish its own: to be confirmed in the headset.
pub const HOLD: Duration = Duration::from_millis(orbiters_core::settings::OrbitSettings::DEFAULT_WHEEL_HOLD_MS as u64);
/// With no press, no laser on them and nothing seen of VRChat's menu for this long, the panels go and nothing is taken to be open: VRChat says nothing of
/// its menus, so a menu taken as open and never confirmed is let go rather than kept over what VRChat shows now (2026-11-29: from 300 s).
pub const IDLE_OPEN: Duration = Duration::from_secs(60);
/// The Quick Menu taken as open with nothing touched for [`IDLE_OPEN`] is not let go at once any more (batch 1201 C: Enzo left it open with All tools up
/// and every part of ours went while VRChat's menu stayed): the eye's picture is looked at every [`IDLE_LOOK_EVERY`]; seen there, it stays; seen gone by
/// trusted looks ([`super::qm_buttons::Verdict::IdleGone`]), it goes; never confirmed either way, it goes after this long (the rule before 2026-11-29).
pub const IDLE_UNSEEN: Duration = Duration::from_secs(300);
pub const IDLE_LOOK_EVERY: Duration = Duration::from_secs(10);


mod camera_pick;
use camera_pick::camera_aim;
mod chip_squeeze;
mod ends;
mod flight_path;
mod ghost;
pub(crate) mod hand_controls;
mod hand_eyes;
mod hand_screen;
pub(crate) mod hand_search;
mod hand_stretch;
mod hand_anchor;
mod hand_place;
mod hand_watch;
mod space_card;
use flight_path::PicturePath;
/// The sheets as SteamVR overlays in the VR sandbox, run by hand (`#[ignore]`d): see its comment.
#[cfg(all(test, windows))]
mod live;
mod menu_log;

mod buttons;
pub use buttons::{idle_step, ButtonRead, IdleStep, MenuButtons, Open};
#[cfg(windows)]
pub(in crate::overlay) use buttons::vrchat_dword as vrchat_setting;
#[cfg(windows)]
pub(in crate::overlay) use buttons::menus_on_screen_settings;
use buttons::*;
mod layout;
pub use layout::{
    camera_column_out, camera_hand_plane, camera_part_quad, camera_part_quad_rolled, camera_places,
    camera_rolled, camera_top_plane, clear_of_sheet, clear_of_sheet_at, flights_for, grown_about,
    laser_on_quick_menu, lies_now, on_camera_top, over_the_quick_menu, quick_menu_places,
    quick_menu_plane, sheet_place, sheet_place_at, sheet_plane, strip_places, wheel_place,
    wheel_plane, Aimed, Flight, Jelly, Plane, Smooth, Tune,
};
pub(crate) use layout::{camera_picture_size, menu_to_show, own_menu, own_places, switched_off};
pub use layout::grip_holding;
pub(in crate::overlay) use layout::CAMERA_PANEL;
use layout::*;
mod camera;
pub(crate) mod frame_clock;
pub(crate) mod held_twin;
#[cfg(test)]
mod held_clock2_sim;
pub use camera::{camera_marks_withdrawn, grips_verified, marks_confirmed, Measuring, PlacedBy};
pub(super) use camera::CameraSearch;
use camera::*;
mod present;
mod riding;
use riding::Riding;
pub(super) mod keyboard;
pub use present::{compose_sheet, page_row, SheetPicture};
pub(super) use present::{compose_part, compose_part_cut, compose_part_cut_parallel, part_shows};
use present::*;


pub struct Cx<'a, 'o> {
    pub overlay: &'a vr::Overlay<'o>,
    pub steamvr: &'a vr::Client,
    pub(in crate::overlay) presenter: &'a mut Presenter,
    pub snap: &'a Arc<Snapshot>,
    pub backend: &'a Ctl,
    pub actions: &'a mut Actions,
    pub input_read: bool,
    /// The touchpads and sticks as this turn's read has them, once someone asked (the sticks alone, `Actions::sticks`, unless the
    /// avatar's pads or the small 3D view read all): the loop's own, which it and the 3D view read too. Fourteen actions asked of SteamVR each
    /// time, and the same answer all through a turn (they change only at the loop's one `Actions::update`).
    pub pads: &'a mut Option<Option<orbiters_n4n0::input::Pads>>,
    pub dashboard: bool,
    /// VRChat has the scene.
    pub in_game: bool,
    /// The person is in no instance of VRChat's: its menu buttons open menus of our own ([`super::before`]), their avatar worn here or not.
    pub before: Option<super::before::Worn>,
    /// Another game has the scene, and its buttons: only the menu asked for by itself shows.
    pub elsewhere: bool,
    /// Where the avatar's mirror stands: what has to be read is before it.
    pub(in crate::overlay) mirror: Option<Quad>,
    /// How long a frame of the headset's is, in seconds.
    pub frame: f32,
    /// How long VRChat's own frames are now, in seconds, when that is known.
    pub game_frame: Option<f32>,
    /// What the panel on the sheet shows of the 3D view, which lives with the overlay's own 3D worlds.
    pub(in crate::overlay) world_status: super::super::worlds::panel::Status,
    pub prediction: f32,
    /// The vsync before this turn, from the loop's one reading of SteamVR's time since vsync (VRChat's frame clock dates the
    /// compositor's records by it without asking again).
    pub vsync: Option<Instant>,
}

/// What a finger is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Touched {
    Part(Zone),
    Keys,
}

/// What a turn asks of the overlay's loop.
#[derive(Clone, Debug, Default)]
pub struct Turn {
    /// A press happened (for the click's sound).
    pub clicked: bool,
    /// The hand holding VRChat's menu, whose grip means nothing to what lies in a panel's hole.
    pub menu_hand: Option<usize>,
    /// What the panel on the sheet asked of the 3D view. The sheet has its own panel, so nothing else opens beside it, and N4N0's menu stays out of this.
    pub(in crate::overlay) worlds: Vec<super::super::worlds::Relayed>,
    /// The menus up now: what a capture must not show over. None with no menu.
    pub(in crate::overlay) menus_up: Vec<super::super::worlds::stereo::MenuBox>,
    /// Those are only VRChat's camera and our tools round it: translating what the camera shows goes on then (batch 1130 M round 10).
    pub camera_only: bool,
    /// Where the sheet has a place for a capture standing small: the middle of its hole, its Z towards who looks, and how far it can reach there.
    pub(in crate::overlay) small_place: Option<(Matrix34, f32)>,
    /// That hole as the backdrop behind the capture needs it: its size, and the sheet's opaque picture around it (worlds/opening.rs).
    pub(in crate::overlay) small_opening: Option<super::super::worlds::opening::Opening>,
    /// What each hand's stick does where its laser is (left, right): moves in the capture lying in the page's hole, flips captures on its side panel, or nothing of ours.
    pub(in crate::overlay) stick_spots: [Option<super::super::worlds::panel::StickSpot>; 2],
    /// What our own menus ask of the avatar worn, in order.
    pub asks: Vec<super::before::Ask>,
    /// The hand whose thumb chooses on our own wheel: its stick is no other program's meanwhile.
    pub wheel_thumb: Option<usize>,
    /// Paint-to-present duration whenever the sheet overlay was updated this turn (for Live performance telemetry).
    pub sheet_presented: Option<Duration>,
}

/// How much of the eye VRChat's window shows, as worked back from Enzo's two pictures: its tiles were 1.4 times the panel's scale, and how far they were off grows with the place on the picture by that.
const WINDOW_SHARE: f32 = 0.716;
const WINDOW_MOVED: [f32; 2] = [0.0, 0.0];
/// Resolve once per frame. A page scroll never uses the walking hand.
pub(super) fn menu_sticks(hand: orbiters_core::settings::Hand) -> (usize, usize) {
    let walk = usize::from(hand != orbiters_core::settings::Hand::Left);
    (walk, 1 - walk)
}


pub struct OrbitVr {
    key: String,
    panels: Panels,
    /// The pictures each part handed SteamVR since the performance record last took them ([`OrbitVr::take_drawn`]).
    handed: HashMap<Zone, u32>,
    tune: Tune,
    tune_seen: Option<std::time::SystemTime>,
    tune_read: Instant,
    wheel_fractions: [Option<f32>; 2],
    /// Which of VRChat's wheels are held before the eyes, and where ([`action_menu_huds`]).
    wheel_huds: [Option<[f32; 2]>; 2],
    /// VRChat opens its wheel on a held menu button, as its setting for the controllers in hand says (read with the tune, once a second).
    hold_opens_wheel: bool,
    /// The rule of the menu button last written to the log.
    rule_noted: Option<(Duration, bool, bool)>,
    /// VRChat opens its Main Menu on a double tap of the menu button, as its setting says (read with the tune, once a second).
    double_tap: bool,
    /// "Menu should be off" pressed while our camera tools showed: they stay away while VRChat's camera stays as OSC said then (batch 1130 L).
    camera_said_off: Option<Option<bool>>,
    /// The count of VRChat's Main Menu's changes its log said last ([`orbiters_core::vrchat_log::MainMenu::changes`]).
    main_menu_changes: Option<u64>,
    /// The same of its holding the player still ([`orbiters_core::vrchat_log::HeldStill`]).
    held_still_changes: Option<u64>,
    /// VRChat's log read for its menus alone, five times a second.
    menu_log: menu_log::MenuLog,
    /// Where VRChat's Quick Menu and its tiles are, and what is pressed on it.
    ghost: ghost::Ghost,
    /// The place of the last of VRChat's moves of the player taken from its log ([`orbiters_core::vrchat_log::PlayerMove::n`]).
    moves_seen: Option<u64>,
    aligning: Option<Aligning>,
    /// Each part on its spring.
    jelly: HashMap<Zone, Jelly>,
    /// The camera's buttons, each on a spring of its own (batch 1206); the plane of VRChat's camera while its tools are up (alone, or beside the
    /// Quick Menu); where the tools floated last turn (a change starts their springs anew).
    camera_jelly: HashMap<Zone, Jelly>,
    /// A laser on the cluster: its springs held, the pointed round button lifted (batch 1207).
    camera_aimed: Aimed,
    /// The cluster's part each hand pointed at last frame: it stays pointed a little past its cell (one logical unit of boundary hysteresis).
    cluster_held: [Option<(Zone, super::Action)>; 2],
    camera_plane_now: Option<Plane>,
    camera_tools_were: Option<orbiters_core::settings::CameraToolsOn>,
    /// The picture of a menu that closed, going (batch 1235); the parts whose overlays stay up until it is there, and all it is of.
    closing: crate::overlay::closing::Closing,
    /// New Year's Day: the tiles of the parts that are up.
    pieces: HashMap<Zone, Vec<[f32; 4]>>,
    leaving: Vec<Zone>,
    left: Vec<Zone>,
    /// The menu open at the closing effect's last turn.
    effect_open: Open,
    /// The parts that ride a hand, while an effect is chosen: kept for them to go on riding it as they close; and those closing now.
    riding: Riding,
    going: Riding,
    /// The controller those are told on this turn, and the pose of it their places go with; none: in the room.
    going_on: Option<(u32, Matrix34)>,
    /// Whether the open menu is told on its hand's controller, and whether what closes is: the tiles left open may lie in the room while their page
    /// goes with an effect on the controller. And from the headset's vsync to its light, asked once.
    menu_way: riding::OnController,
    effect_way: riding::OnController,
    photons: Option<f32>,
    /// Where each part floating with the camera's tools was seen last turn, and their flights to where the tools float now ([`Flight`]).
    camera_parts_seen: HashMap<Zone, Matrix34>,
    camera_flights: HashMap<Zone, Flight>,
    /// The hand holding the menu, smoothed; when this began, for the springs' changing characters; whether this asked for a capture in 3D, which goes when the menu goes; whether the camera
    /// was open.
    smooth: Option<(usize, Smooth)>,
    born: Instant,
    showed_view: bool,
    camera_was: Option<bool>,
    buttons: MenuButtons,
    /// What was last noted for the menu mismatch reports, to note only changes ([`crate::mismatch::note_change`]).
    noted: Noted,
    block: Block,
    /// The grips taken from VRChat on the standalone menu, by the trigger's rules (batch 1202 round 4), and each grip as last read.
    grip_block: Block,
    /// "Grab to drag" (batch 1235): where the person put the camera's tools, the hand that holds them, and each hand's grip while it is ours for that.
    tools_drag: super::tools_drag::ToolsDrag,
    tools_grip: [bool; 2],
    grip_was: [bool; 2],
    /// Each hand's finger at our parts ([`OrbitVr::fingers_turn`]), where its tip was last read, and whether its touch was felt already.
    fingers: [fingers::Finger<Touched>; 2],
    index_tips: [Option<V3>; 2],
    touched: [bool; 2],
    #[cfg(test)]
    faces_for_tests: Vec<fingers::Face<Touched>>,
    /// The standalone menu (batch 1202 round 3): asked by the wrist's N4N0 button, fixed in the play space ([`super::standalone`]).
    standalone: super::standalone::Standalone,
    /// What its ends show a hand that comes near, and its size as the settings last had it and as they were last told.
    ends: ends::Ends,
    stand_size: [Option<f32>; 2],
    standalone_ask: Option<super::standalone::Ask>,
    /// When that was asked: what cannot show for longer than [`ASK_WAITS`] is forgotten.
    standalone_asked: Instant,
    /// The page it opens on instead of its first ([`OrbitVr::ask_page`]).
    on_page: Option<super::super::worlds::PaneAsk>,
    /// The page where one chooses which menus N4N0 is round goes on in the menu asked for by itself: the one it was opened from was just turned off.
    keeps_page: bool,
    /// The person's room this turn, and where it was the turn before (`overlay::room`).
    stands_in: crate::overlay::room::Room,
    stood_in: Option<Matrix34>,
    /// VRChat is being started from one of our menus: they close at the next turn ([`Self::make_room`]).
    room: bool,
    /// What stands there is the page of a code pressed in the view, alone, not the menu ([`Panels::page_from_view`]).
    web_stand: bool,
    stuck: Stuck,
    lasers: Lasers,
    handles: HashMap<Zone, vr::OverlayHandle>,
    /// What each part's overlay was last told (width, alpha), so an unchanged value is not told again (LIGHT-VR-5).
    sent: Sent,
    /// Parts SteamVR refused an overlay, and when.
    refused: HashMap<Zone, Instant>,
    /// Where the Quick Menu opened; where a page opened from the wheel goes.
    plane: Option<Plane>,
    takeover_plane: Option<Plane>,
    /// VRChat's camera panel: what reads its window while its camera is open, where it was last seen, and how many looks in a row saw it.
    camera_watch: Option<CameraWatch>,
    camera_retired: Vec<CameraWatch>,
    camera_panel_seen_ns: Option<u64>,
    camera_measured_width: Option<f32>,
    camera_clearance: f32,
    camera_exclusion: Vec<(camera_track::Found, [f32;2], camera_track::Mirror, Matrix34)>,
    camera_stereo_at: Option<Instant>,
    camera_follow: super::camera_track::Follow,
    camera_reopen: camera_track::Reopen,
    /// VRChat's camera panel by VRChat's own rules, with no picture read (the default; `OrbitSettings::camera_pattern` off).
    camera_reckon: super::camera_reckon::Reckon,
    /// Keeps `camera_reckon` on VRChat's own pose of its panel (batch 1201 G), and the newest pose of it already used (the shared clock's ns).
    camera_resync: super::camera_reckon::Resync,
    /// How many of the resync's unlearnt worlds the log has said.
    camera_resync_unlearnt_said: u32,
    camera_pose_seen_ns: u64,
    /// A real session's record of the camera's copy (dev builds: `camera_session`).
    camera_session: super::camera_session::Recorder,
    /// A put of the copy being slid in: when it began, and how far it was from where it went (room metres).
    camera_blend: Option<(Instant, [f32; 3])>,
    /// Reposition (batch 1206): a press measuring, the reader of its pictures (and those stopping), and the ease onto what it measured (when it
    /// began, and where the tools were in the new place's frame).
    camera_reposition: super::camera_reposition::Reposition,
    camera_looker: Option<super::camera_reposition::Looker>,
    camera_lookers_retired: Vec<super::camera_reposition::Looker>,
    /// An opening's quick reading of the eyes' pictures for VRChat's panel (`panel_spot`), those stopping, and what its readings said.
    camera_spotter: Option<super::panel_spot::Spotter>,
    camera_spotters_retired: Vec<super::panel_spot::Spotter>,
    camera_spot_seen: super::panel_spot::Agreeing,
    camera_reposition_ease: Option<(Instant, Matrix34, Duration)>,
    /// The last reader's cost (milliseconds: reading, finding, solving; how many looks), said with the press's result.
    camera_reposition_cost: Option<([f32; 3], usize)>,
    /// When the keeper's stopped reader may be started again, and the wait before that try.
    camera_looker_retry: (Option<Instant>, Duration),
    /// The worn avatar's N4N0 draws the camera marks (`Snapshot::worn_marks`), and the copy is to be kept on the panel by them (the camera's
    /// Translate or QR code page is up, its tools show): both as of the last turn.
    camera_worn_marks: bool,
    camera_keep_wanted: bool,
    camera_keep_offered: bool,
    /// The overlay was paused with the camera's reading stopped ([`OrbitVr::camera_pause`]): at its return the panel is read again (CT1).
    camera_paused: bool,
    /// Settings › Reposition on grab (`OrbitSettings::camera_grab_reposition`): a grip that picks VRChat's camera up re-aligns the tools on it.
    camera_grab_reposition: bool,
    camera_grab_window: super::camera_reposition::GrabWindow,
    /// The sandbox's lab wants keeping as if Translate were on (debug builds in the VR sandbox only).
    camera_keep_lab: bool,
    /// The keeper's measures since its last line: kept, not, and the last reason why not.
    camera_keep_tally: (u32, u32, Option<&'static str>),
    /// The press under way's flight record ([`rp::PressTrace`]), written when it ends.
    camera_press_trace: Option<super::camera_reposition::PressTrace>,
    /// The sandbox's history probe ([`Self::camera_history_probe`]): turns counted; and the lab's stall of the overlay (ms, every so many turns).
    camera_history_turns: u32,
    camera_history_devices: [Option<u32>; 2],
    /// The keyboard under the page that is typed in (batch 1253).
    keyboard: keyboard::HeadsetKeyboard,
    /// The hand player in the headset (batch 1214).
    hand: hand_screen::HandScreen,
    /// The hand players of the people around, followed (batch 1214, step 4).
    hand_watch: hand_watch::HandWatch,
    /// The eye's reader for both.
    hand_eyes: hand_eyes::Eyes,
    /// The hand player was open, or one around followed, at the last turn (one more turn after puts their lasers and their
    /// trigger block away).
    hand_beams: bool,
    /// What the play space has to say while no menu is up.
    space_card: space_card::SpaceCard,
    card_lasers_on: bool,
    /// A laser was drawn on one of them at the last turn (the next one without puts it away).
    hand_lasers_on: bool,
    camera_lab_stall: Option<[u32; 2]>,
    /// SteamVR's head and hands as it said them, unpredicted, at the last history check, and when.
    camera_history_said: Option<(Instant, [Option<Matrix34>; 3])>,
    /// What VRChat's tree said of the marks (`Snapshot::worn_marks`), for the log.
    camera_worn_marks_said: Option<bool>,
    /// The avatar worn when last looked (another one forgets the camera's way up).
    camera_avatar_seen: Option<String>,
    /// VRChat's camera mask Local User (`Snapshot::camera_local_user`): off, a press says to turn it on.
    camera_local_user: Option<bool>,
    /// Keeping now: its reader is `camera_looker`, its measures `camera_keeper`.
    camera_keeping: bool,
    camera_keeper: super::camera_reposition::Keeper,
    /// A 3D picture or a recording runs or counts down: no press, no marks asked for (the kit draws none into what it records).
    camera_capture_busy: bool,
    shutter: Shutter,
    camera_roll: CameraRoll,
    /// What kept every panel of ours off at the last turn, as last logged (batch 1207: a sandbox turn showed nothing and no line said why).
    gate_said: Option<[bool; 6]>,
    /// `camera-follow` asked for a burst measure ([`OrbitVr::ask_camera_measure`]), taken at the next turn.
    camera_burst_wanted: bool,
    /// Every press's and burst's result since `camera-follow` last took them ([`OrbitVr::take_camera_measures`]); at most the last 16.
    camera_measures: Vec<super::camera_reposition::Measure>,
    camera_keep_frame_time: Duration,
    camera_keep_interval: Option<Instant>,
    /// The newest `vrchat_world_moved_ns` already told to `camera_resync`.
    camera_world_moved_seen_ns: u64,
    /// VRChat's grab on each hand's grip pull, as its binding has it (read when the camera opens), and each grip as it decides it.
    camera_grab_clicks: Option<[Option<super::vrchat_grip::Click>; 2]>,
    camera_grips: super::vrchat_grip::Grips,
    camera_reckon_logged: super::super::vr_log::Every,
    /// VRChat's frame clock and the hands held for its frame (batch 1227 B, [`held_twin`]): nightly.22's, used while "Follow VRChat's
    /// frame timing" is off (the default).
    camera_twin: held_twin::FrameTwin,
    camera_twin_logged: super::super::vr_log::Every,
    /// "Follow VRChat's frame timing" at this turn (`OrbitSettings::camera_frame_clock`): the shared clock and frame clock 2's placing.
    camera_clock2: bool,
    /// The controller carrying the held camera's tools, and its pose at this turn's display ([`held_twin::Carry::Device`]).
    camera_carrier: Option<(u32, Matrix34)>,
    /// The controller holding the standalone menu this turn, and the pose the menu was laid on it with.
    standalone_carrier: Option<(u32, Matrix34)>,
    /// The way over between our turn's prediction and VRChat's frame's hands, and when it last stepped (batch 1227 frame-clock2).
    camera_ease: held_twin::Ease,
    camera_ease_at: Option<Instant>,
    /// Each hand's speed at this turn's poll (m/s; none from the sandbox's driver), for the recorder.
    camera_hand_speed: [f32; 2],
    camera_speed_from: Option<(Instant, [Option<[f32; 3]>; 2])>,
    /// What placed the held camera's tools at the last turn, and the grips then (for the take's dating).
    camera_held_path: held_twin::HeldPath,
    camera_grips_was: [bool; 2],
    camera_pulls_was: Option<(Instant, [Option<f32>; 2])>,
    /// The divergence alarm as last said in the log (batch 1227 D).
    camera_off_vrchat_said: bool,
    /// The avatar's eye height as VRChat last said it (metres): a lining up is kept per avatar and per its size (batch 1227 D round 2).
    pub(super) camera_eye: Option<f32>,
    /// The resync's summary line, every few seconds while it compares (batch 1227 D).
    camera_resync_said: super::super::vr_log::Every,
    /// The last panel the picture reader placed, and when: in the sandbox, what the reckoning is checked against.
    camera_sighting: Option<(Instant, Matrix34)>,
    /// The last one placed with both eyes (its width measured), not yet used: what measures the panel (Request 18, batch 1129 J).
    camera_stereo_sighting: Option<super::camera_reckon::Sighting>,
    /// This opening's measuring.
    camera_measuring: Measuring,
    /// The laser dragging the camera's tools onto VRChat's camera while the person lines them up: its hand, the point of the panel it took (units
    /// from the middle, y down), and the corner that stays when it took a corner (batch 1129 J).
    camera_drag: Option<(usize, [f32; 2], Option<[f32; 2]>)>,
    camera_lining: bool,
    before_line_up: Option<([f32; 3], f32)>,
    /// When the fits' file was last read for what the window asked, and how often it is looked at (round 2).
    camera_fits_seen: Option<std::time::SystemTime>,
    camera_fits_looked: super::super::vr_log::Every,
    camera_epoch: Instant,
    camera_side: camera_track::Side,
    hole_logged: super::super::vr_log::Every,
    /// What the headset shows, kept when asked (`ORBITERS_VR_PICTURES`).
    moments: super::super::eye_picture::Moments,
    /// VRChat's Quick Menu taken away by one of its own buttons (I-qm-leave): the clicks VRChat gets (no overlay, no trigger taken), and looks at its tabs in the eye's
    /// picture after one ([`super::qm_buttons`]).
    qm_clicks: super::qm_buttons::ClickWatch,
    /// Clicks VRChat gets beside the hand of its Quick Menu (or of the last press), whatever is taken as open: a Respawn's evidence when its laser
    /// was on that menu's panel ([`MenuButtons::quick_menu_activated`]).
    menu_clicks: super::qm_buttons::ClickWatch,
    qm_check: super::qm_buttons::QmCheck,
    wheel_check: super::qm_buttons::WheelCheck,
    camera_search: CameraSearch,
    qm_sight: Option<super::qm_buttons::Sight>,
    /// When it was asked last: let go of some time after, with the eye's mirror it holds.
    qm_sight_asked: Option<Instant>,
    /// The hand its last look was on.
    qm_sight_hand: Option<usize>,
    headset_worn: bool,
    qm_taken: Open,
    /// The buttons' releases when looks were last planned ([`MenuButtons::releases`]).
    qm_releases: u32,
    camera_seen: Option<Instant>,
    camera_looks: u32,
    camera_input_logged:super::super::vr_log::Every,
    /// What became of the camera's looks since the last line about them in `vr-test.log`.
    camera_verdicts: CameraVerdicts,
    camera_pose_logged: super::super::vr_log::Every,
    camera_clock_logged: super::super::vr_log::Every,
    /// The head lately, for where it was when a look's frame was taken.
    camera_heads: std::collections::VecDeque<(Instant, Matrix34,[Option<Matrix34>;2])>,
    trigger_was: [bool; 2],
    pointing_since: Instant,
    /// When the eye's picture was last looked at because nothing was touched ([`idle_step`]).
    idle_looked: Option<Instant>,
    /// When where a laser is on the camera's parts was last noted.
    laser_said: super::super::vr_log::Every,
    /// When the camera's buttons' places were last written to the log, and whether a flight was under way then.
    camera_parts_said: super::super::vr_log::Every,
    camera_flying_said: bool,
    last_turn: Instant,
    instance: Option<String>,
    told: Option<OrbitStatus>,
    /// Where the hands last pointed.
    pointers: LaserHold,
    camera_triggers: [super::block::CameraTrigger; 2],
    /// Each hand's press a panel other than the camera's took, until that hand's own read says let go ([`route_pointer`]).
    panel_press: [bool; 2],
    trigger_owner: [Option<Zone>; 2],
    camera_squeezes: [chip_squeeze::Squeeze; 2],
    overrides_asked: bool,
    /// The hand whose laser moves the pointer.
    active: Option<usize>,
    last_shown: bool,
    /// The sheet as one picture: its back with its head, its page on it.
    sheet: SheetPicture,
    /// The sheet's last picture was not taken by SteamVR: its controls are not pressable until one is.
    sheet_unshown: bool,
    /// Hardware D3D11 sheet renderer bound to `Presenter`'s device (identified by raw COM pointer) so sheets
    /// render directly into SteamVR's double-buffered texture without CPU rasterization or PCIe uploads.
    #[cfg(windows)]
    gpu_sheet: Option<(usize, super::gpu_sheet::GpuSheetRenderer)>,
    #[cfg(windows)]
    gpu_sheet_failed: bool,
    /// The sheet went the GPU's way last turn.
    #[cfg(windows)]
    gpu_sheet_used: bool,
    /// Our own menus before VRChat has any ([`super::before`]).
    before: Before,
    /// When all menus/sheets/camera tools last closed, and whether idle VRAM/RAM eviction has run for this closed stretch.
    menus_closed_since: Option<Instant>,
    idle_evicted: bool,
}

/// What was asked while nothing could show it (VRChat loads) waits this long.
const ASK_WAITS: Duration = Duration::from_secs(10);

/// Our own menus' turn-to-turn memory, all of it empty but while the person is in no instance of VRChat's.
#[derive(Default)]
struct Before {
    /// They were the ones last turn.
    was: bool,
    wheel: Option<(usize, super::before::Wheel)>,
    lining_up: Option<super::before::LiningUp>,
    /// Its first page was opened with the Quick Menu.
    homed: bool,
    /// Our Quick Menu is up since then, for the log: how long it stood, and what it showed as it closed.
    since: Option<(Instant, Option<super::panels::Sheet>)>,
    asks: Vec<super::before::Ask>,
    /// What the thumb or a trigger chose with no part of ours pressed clicks with this. (A part pressed has clicked by the turn its ask is said.)
    clicks: bool,
    /// VRChat's setting that a flick of the stick chooses on its wheel.
    flick: bool,
}

impl Drop for OrbitVr {
    fn drop(&mut self) {
        // Teardown owns this OrbitVr while borrowing the live SteamVR Client. Normal camera
        // closing only retires readers; shutdown joins before Client::drop cleans its interfaces.
        if let Some(watch) = self.camera_watch.as_mut() { watch.finish(); }
        for watch in &mut self.camera_retired { watch.finish(); }
        if let Some(looker) = self.camera_looker.as_mut() { looker.finish(); }
        for looker in &mut self.camera_lookers_retired { looker.finish(); }
        // Dropped, each is joined.
        self.camera_spotter = None;
        self.camera_spotters_retired.clear();
        self.hand_eyes.finish();
    }
}

/// Whether the page of these menus is on the hand that opened them: around VRChat's Quick Menu, which is on that hand. The wheel's page and the
/// camera's stand in the room where they opened, and so does the menu asked for by itself (`standalone`), wherever it is then put.
fn on_a_hand(menu: Option<Around>, standalone: bool) -> bool {
    menu == Some(Around::QuickMenu) && !standalone
}

/// Controller `device` and its pose `lead` seconds from now, while it is tracked.
fn device_ahead(steamvr: &vr::Client, lead: f32, device: u32) -> Option<(u32, Matrix34)> {
    let mut poses = [Pose::default(); MAX_DEVICES];
    steamvr.predicted_poses(Universe::Standing, lead, &mut poses);
    poses.get(device as usize).filter(|p| p.pose_is_valid).map(|p| (device, p.device_to_absolute))
}

/// From the hand as it was asked for until now to the hand as it is from this turn on, when a menu on `device` goes to the controller or back to the room:
/// what follows it is carried by that, or the menu would leap as far as the hand goes between the two moments.
fn led_otherwise(steamvr: &vr::Client, leads: &riding::Leads, device: u32) -> Option<Matrix34> {
    let ((_, then), (_, now)) = device_ahead(steamvr, leads.was?, device).zip(device_ahead(steamvr, leads.law, device))?;
    Some(space::compose(&now, &space::inverse(&then)))
}

impl OrbitVr {
    /// In a Mac's headset, where some tools have nothing to work on.
    pub fn on_a_mac(mut self, yes: bool) -> Self {
        if yes {
            self.panels.in_a_macs_headset();
        }
        self
    }

    pub fn new(overlay: &vr::Overlay, key: &str, backend: Ctl) -> anyhow::Result<Self> {
        let now = Instant::now();
        Ok(Self {
            key: format!("{key}.orbit"),
            panels: Panels::new(backend, 2.0, true).with_page_worker(),
            handed: Default::default(),
            tune: Tune::read().unwrap_or_default(),
            tune_seen: None,
            tune_read: now,
            wheel_fractions: action_menu_sizes(),
            wheel_huds: action_menu_huds(),
            hold_opens_wheel: true,
            rule_noted: None,
            double_tap: false,
            camera_said_off: None,
            main_menu_changes: None,
            held_still_changes: None,
            menu_log: Default::default(),
            ghost: Default::default(),
            moves_seen: None,
            aligning: None,
            jelly: HashMap::new(),
            camera_jelly: HashMap::new(),
            camera_aimed: Aimed::default(),
            cluster_held: [None; 2],
            camera_plane_now: None,
            camera_tools_were: None,
            closing: crate::overlay::closing::Closing::new(&format!("{key}.orbit"), SORT_ORDER + 2),
            pieces: HashMap::new(),
            leaving: Vec::new(),
            left: Vec::new(),
            effect_open: Open::Closed,
            riding: Riding::default(),
            going: Riding::default(),
            going_on: None,
            menu_way: Default::default(),
            effect_way: Default::default(),
            photons: None,
            camera_parts_seen: HashMap::new(),
            camera_flights: HashMap::new(),
            smooth: None,
            born: now,
            showed_view: false,
            camera_was: None,
            buttons: MenuButtons::default(),
            noted: Noted::default(),
            block: Block::default(),
            grip_block: Block::default(),
            tools_drag: Default::default(),
            tools_grip: [false; 2],
            grip_was: [false; 2],
            fingers: Default::default(),
            index_tips: [None; 2],
            touched: [false; 2],
            #[cfg(test)]
            faces_for_tests: Vec::new(),
            standalone: super::standalone::Standalone::resizable(1.0),
            ends: Default::default(),
            stand_size: [None; 2],
            standalone_ask: None,
            standalone_asked: Instant::now(),
            on_page: None,
            keeps_page: false,
            room: false,
            web_stand: false,
            stands_in: Default::default(),
            stood_in: None,
            stuck: Stuck::start(),
            lasers: Lasers::new(overlay, &format!("{key}.orbit"))?,
            handles: HashMap::new(),
            sent: Sent::default(),
            refused: HashMap::new(),
            plane: None,
            takeover_plane: None,
            camera_watch: None,
            camera_retired: Vec::new(),
            camera_panel_seen_ns: None,
            camera_measured_width: None,
            camera_clearance: 0.,
            camera_exclusion: Vec::new(),
            camera_stereo_at: None,
            pointers: LaserHold::default(),
            camera_triggers: Default::default(),
            panel_press: [false; 2],
            trigger_owner: [None; 2],
            camera_squeezes: Default::default(),
            camera_follow: Default::default(),
            camera_reopen: Default::default(),
            camera_reckon: Default::default(),
            camera_resync: Default::default(),
            camera_resync_unlearnt_said: 0,
            camera_pose_seen_ns: 0,
            camera_session: super::camera_session::Recorder::for_app(),
            camera_blend: None,
            camera_reposition: Default::default(),
            camera_looker: None,
            camera_lookers_retired: Vec::new(),
            camera_spotter: None,
            camera_spotters_retired: Vec::new(),
            camera_spot_seen: Default::default(),
            camera_reposition_ease: None,
            camera_reposition_cost: None,
            camera_looker_retry: (None, Duration::ZERO),
            camera_worn_marks: false,
            camera_keep_wanted: false,
            camera_keep_offered: false,
            camera_paused: false,
            camera_grab_reposition: false,
            camera_grab_window: Default::default(),
            camera_keep_lab: false,
            camera_keep_tally: (0, 0, None),
            camera_press_trace: None,
            camera_history_turns: 0,
            camera_history_devices: [None; 2],
            keyboard: Default::default(),
            hand: hand_screen::HandScreen::new(),
            hand_watch: hand_watch::HandWatch::new(),
            hand_eyes: hand_eyes::Eyes::new(),
            hand_beams: false,
            space_card: Default::default(),
            card_lasers_on: false,
            hand_lasers_on: false,
            camera_lab_stall: None,
            camera_history_said: None,
            camera_worn_marks_said: None,
            camera_avatar_seen: None,
            camera_local_user: None,
            camera_capture_busy: false,
            shutter: Default::default(),
            camera_roll: Default::default(),
            gate_said: None,
            camera_burst_wanted: false,
            camera_measures: Vec::new(),
            camera_keeping: false,
            camera_keeper: Default::default(),
            camera_keep_frame_time: Duration::ZERO,
            camera_keep_interval: None,
            camera_world_moved_seen_ns: 0,
            camera_grab_clicks: None,
            camera_grips: Default::default(),
            camera_reckon_logged: Default::default(),
            camera_twin: Default::default(),
            camera_twin_logged: Default::default(),
            camera_clock2: false,
            camera_carrier: None,
            standalone_carrier: None,
            camera_ease: Default::default(),
            camera_ease_at: None,
            camera_hand_speed: [0.0; 2],
            camera_speed_from: None,
            camera_held_path: held_twin::HeldPath::Lying,
            camera_grips_was: [false; 2],
            camera_pulls_was: None,
            camera_off_vrchat_said: false,
            camera_eye: None,
            camera_resync_said: Default::default(),
            camera_sighting: None,
            camera_stereo_sighting: None,
            camera_measuring: Measuring::default(),
            camera_drag: None,
            camera_lining: false,
            before_line_up: None,
            camera_fits_seen: None,
            camera_fits_looked: Default::default(),
            camera_epoch: now,
            camera_side: Default::default(),
            hole_logged: Default::default(),
            moments: Default::default(),
            qm_clicks: Default::default(),
            menu_clicks: Default::default(),
            qm_check: Default::default(),
            wheel_check: Default::default(),
            camera_search: Default::default(),
            qm_sight: None,
            qm_sight_asked: None,
            qm_sight_hand: None,
            headset_worn: true,
            qm_taken: Open::Closed,
            qm_releases: 0,
            camera_seen: None,
            camera_looks: 0,
            camera_input_logged:Default::default(),
            camera_verdicts:Default::default(),
            camera_pose_logged:Default::default(),
            camera_clock_logged:Default::default(),
            camera_heads: Default::default(),
            trigger_was: [true; 2],
            pointing_since: now,
            idle_looked: None,
            laser_said: Default::default(),
            camera_parts_said: Default::default(),
            camera_flying_said: false,
            last_turn: now,
            instance: None,
            told: None,
            overrides_asked: false,
            active: None,
            last_shown: false,
            sheet: SheetPicture::default(),
            sheet_unshown: false,
            #[cfg(windows)]
            gpu_sheet: None,
            #[cfg(windows)]
            gpu_sheet_failed: false,
            #[cfg(windows)]
            gpu_sheet_used: false,
            before: Before::default(),
            menus_closed_since: None,
            idle_evicted: false,
        })
    }

    /// Once menus stay closed for `IDLE_EVICT`, drops rested panels, sheet caches, hidden SteamVR overlay handles +
    /// D3D11 textures, and GPU sheet texture banks so idle VR RAM/VRAM drops near zero.
    fn maybe_evict_idle(&mut self, cx: &mut Cx<'_, '_>, now: Instant) {
        const IDLE_EVICT: Duration = Duration::from_secs(20);
        // The look at VRChat's menus holds SteamVR's mirror of an eye (some 44 MB of graphics memory on a Quest Pro): started again by
        // the next look. Not while one is under way, whose end its thread's join would wait for.
        const SIGHT_KEPT: Duration = Duration::from_secs(20);
        if self.qm_sight.as_ref().is_some_and(|s| !s.busy) && self.qm_sight_asked.is_none_or(|t| now.saturating_duration_since(t) >= SIGHT_KEPT) {
            self.qm_sight = None;
        }
        if self.idle_evicted {
            return;
        }
        let since = *self.menus_closed_since.get_or_insert(now);
        if now.saturating_duration_since(since) < IDLE_EVICT {
            return;
        }
        self.idle_evicted = true;
        // The worlds' pictures stay (12 MB at most): a menu opened again shows them in its first frame (batch 1233).
        self.panels.evict_idle_caches(true);
        self.give_back_hidden(cx.overlay, cx.presenter);
        self.closing.rest(cx.overlay, cx.presenter);
        self.keyboard.give_back(cx.overlay, Some(cx.presenter));
        #[cfg(windows)]
        if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
            gpu.clear_all_textures();
        }
        self.sheet.release();
        cx.presenter.trim();
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.space_card.destroy(overlay);
        self.keyboard.destroy(overlay);
        self.ends.destroy(overlay, None);
        self.closing.destroy(overlay);
        for handle in self.handles.values() {
            let _ = overlay.destroy(*handle);
        }
        self.lasers.destroy(overlay);
        self.hand.destroy(overlay);
        self.hand_watch.destroy(overlay);
    }

    /// SteamVR's overlay slots are all taken and the 3D view needs some: the overlays of the parts not up now go back (the wheel's, the
    /// camera's, a page's, while they are away). Says how many.
    /// The camera's parts not up give their SteamVR slots back at once (batch 1206: the cluster has more parts than the column had, and with the
    /// Quick Menu's beside it more are up together; slots all taken made tools invisible before, `slots.rs`). Each is made again when it shows.
    /// With both hands' rings off in Settings (batch 1210), the wheel's parts not up give theirs back too: they never show again until a ring is on.
    fn give_back_camera_parts(&mut self, cx: &mut Cx<'_, '_>, up: &[Zone]) {
        let rings_off = !cx.snap.settings.orbit.around_wheel_in_vr();
        for zone in parts_to_give_back(&self.handles, up, rings_off) {
            if let Some(h) = self.handles.remove(&zone) {
                let _ = cx.overlay.destroy(h);
                cx.presenter.forget(h);
                self.sent.forget(h);
            }
        }
    }

    pub fn give_back_hidden(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) -> usize {
        let up: Vec<Zone> = self.panels.all().map(|p| p.zone).collect();
        let gone = make_room(&mut self.handles, &mut self.refused, &up, |h| overlay.is_visible(h));
        for h in &gone {
            let _ = overlay.destroy(*h);
            presenter.forget(*h);
            self.sent.forget(*h);
        }
        gone.len() + usize::from(self.keyboard.give_back(overlay, Some(presenter)))
    }

    /// Says to Settings whether the block can work. SteamVR's own setting is turned on here once, as the panels are wanted; that it can be turned off again in SteamVR is the person's.
    fn overrides(&mut self, cx: &Cx<'_, '_>) {
        let mut on = cx.steamvr.setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY);
        if on != Some(true) && !self.overrides_asked {
            self.overrides_asked = true;
            if cx.steamvr.set_setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY, true) {
                on = cx.steamvr.setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY);
            }
        }
        let status = OrbitStatus {
            #[cfg(target_os = "macos")]
            recording_windows: None,
            note: (on != Some(true)).then(|| mark("SteamVR's \"Experimental overlay input overrides\" (Settings, Developer) is off: pointing at a panel still presses in VRChat too.").to_string()),
            needs: None,
            pointing: None,
            steamvr_overrides: on,
            camera_note: self.camera_note(cx.snap),
            camera_provisional: self.camera_watch.is_some() && (self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured()),
            camera_panel_seen_ns: self.camera_panel_seen_ns,
            camera_scale_measured: self.camera_scale_measured(),
            camera_marks: (self.camera_reposition.wants_marks() || self.camera_keeping) && !self.camera_capture_busy,
        };
        if self.told.as_ref() != Some(&status) {
            cx.backend.orbit_status(status.clone());
            self.told = Some(status);
        }
    }

    /// Losing proximity dismisses our own controls. It says nothing about a
    /// Quick Menu or its confirmation dialog in VRChat. Keep tracking that
    /// menu until a press, a world change or a new look says it closed.
    pub fn headset(&mut self, worn: bool) {
        if self.headset_worn == worn { return; }
        self.headset_worn = worn;
        super::super::vr_log::line(&format!("headset worn={worn}, menu={:?}, main={}", self.buttons.open(), self.buttons.main_menu())); // i18n: not shown (headset diagnostics)
        if !worn { self.standalone.close(); }
        self.buttons.headset_change(worn, &mut self.qm_check, Instant::now());
    }

    /// Whether that hand's finger is at one of these parts: it is at nothing else then.
    pub(in crate::overlay) fn finger_here(&self, hand: usize) -> bool {
        self.fingers[hand].at().is_some()
    }

    /// Where the person's room is from this turn on.
    pub fn room_is(&mut self, room: crate::overlay::room::Room) {
        self.stands_in = room;
    }

    /// The wrist's N4N0 button, N4N0's menu button or the service's request: the standalone menu toggles or opens at the next turn.
    pub fn ask_standalone(&mut self, ask: super::standalone::Ask) {
        use super::standalone::Ask;
        // Pressed twice while nothing could show: as if it had opened and closed.
        self.standalone_ask = if (self.standalone_ask, ask) == (Some(Ask::Toggle), Ask::Toggle) { None } else { Some(ask) };
        self.standalone_asked = Instant::now();
    }

    /// The pane beside a small 3D view, or the card of a picture just taken, asks for a page: the menu opens on it.
    pub(in crate::overlay) fn ask_page(&mut self, page: super::super::worlds::PaneAsk) {
        self.on_page = Some(page);
        self.standalone_ask = Some(super::standalone::Ask::Open);
        self.standalone_asked = Instant::now();
    }

    /// Play was pressed here and VRChat starts: every menu of ours that is open closes, as if its person had closed it.
    pub(in crate::overlay) fn make_room(&mut self) {
        self.room = true;
    }

    /// A menu of ours, or what goes round VRChat's, is open.
    pub(in crate::overlay) fn menu_is_open(&self) -> bool {
        self.standalone.is_open() || self.panels.open_menu().is_some()
    }

    /// The menu asked for by itself is up (a code's page on that stand is not it).
    pub(in crate::overlay) fn stands_open(&self) -> bool {
        self.standalone.is_open() && !self.web_stand
    }

    /// What the service says, where our own Quick Menu's first page shows it.
    pub(in crate::overlay) fn notices(&mut self, notices: Vec<crate::controller::Notice>) {
        self.panels.launcher_notices(notices);
    }

    /// A code marked in the view was pressed: its page opens, over VRChat's camera while that is up, else before the person.
    pub(in crate::overlay) fn open_page_from_view(&mut self, url: &str) {
        self.panels.open_from_view(url);
    }

    /// Each turn: whether a laser is on such a mark ([`Panels::page_ahead`]).
    pub(in crate::overlay) fn page_ahead(&mut self, pointed: bool, snap: &Snapshot) {
        self.panels.page_ahead(pointed, snap);
    }

    /// Whether the page of a code pressed in the view stands by itself this turn, `camera`: VRChat's camera shows for it to lie over. The menu asked for
    /// meanwhile takes its place, as does the camera; whatever took the stand away (the headset off, the dashboard) took the page with it.
    fn web_stands(&mut self, camera: bool) -> bool {
        let page = self.panels.page_from_view();
        if self.web_stand {
            let taken = !self.standalone.is_open() || self.standalone_ask.is_some();
            if taken && page {
                self.panels.close_page_from_view();
            }
            if taken || !page || camera {
                self.standalone.close();
                self.web_stand = false;
            }
            return self.web_stand;
        }
        page && !camera && self.standalone_ask.is_none() && !self.standalone.is_open()
    }

    /// True while a sheet list, tab pill slide, or panel appear spring is actively animating.
    pub fn animating(&self) -> bool {
        // The held camera's tools are placed once each refresh just after its vsync (batch 1227 B): each turn's placing is for the very
        // next display, the moment their carrier's offset is reckoned for.
        self.panels.animating() || self.camera_carried() || self.closing.playing()
    }

    /// The held camera's tools are being placed beside VRChat's panel: one turn each refresh just after its vsync, also in Optimized
    /// mode (at its 33 ms the tools would miss the panel by 8 to 30 mrad on a hand's turn, 30 to 130 on a body's: `held_twin` tests).
    pub fn camera_carried(&self) -> bool {
        self.camera_reckon.held_hand().is_some() && self.camera_plane_now.is_some()
    }

    /// With [`Tune::align`]: the free hand's grip holds the plane; letting go saves where it lies on the hand that holds the menu.
    fn align(&mut self, open: Open, grips: [bool; 2], devices: &[Option<u32>; 2], poses: &[Pose; MAX_DEVICES], size: f32) {
        let hand = match open {
            Open::Wheel(hand) | Open::QuickMenu(hand) => hand,
            Open::Closed => {
                self.aligning = None;
                return;
            }
        };
        // (Laid by hand on what a hand holds only: before the eyes it is where VRChat's own "HUD Position" says.)
        if matches!(open, Open::Wheel(hand) if self.wheel_huds[hand].is_some()) {
            self.aligning = None;
            return;
        }
        let (Some(holder), Some(free)) = (devices[hand], devices[1 - hand]) else { return };
        let (holder, free) = (poses[holder as usize].device_to_absolute, poses[free as usize].device_to_absolute);
        let wheel = matches!(open, Open::Wheel(_));
        match self.aligning {
            None if grips[1 - hand] => {
                if let Some(plane) = self.plane {
                    self.aligning = Some(Aligning { held: space::compose(&space::inverse(&free), &plane.frame), scaling: None });
                }
            }
            Some(mut aligning) if grips[1 - hand] => {
                let apart = space::length(space::sub(space::position(&free), space::position(&holder)));
                if grips[hand] {
                    let from = aligning.scaling.get_or_insert((apart.max(0.01), if wheel { self.tune.wheel_radius } else { self.tune.qm_unit }));
                    let scaled = from.1 * apart / from.0;
                    if wheel {
                        self.tune.wheel_radius = scaled;
                    } else {
                        self.tune.qm_unit = scaled;
                    }
                } else {
                    aligning.scaling = None;
                }
                self.aligning = Some(aligning);
                let unit = if wheel { self.tune.wheel_radius / 100.0 } else { self.tune.qm_unit };
                self.plane = Some(Plane { frame: space::compose(&free, &aligning.held), unit: unit * size });
            }
            Some(aligning) => {
                self.aligning = None;
                let on_hand = to_saved(&space::compose(&space::inverse(&holder), &space::compose(&free, &aligning.held)));
                if wheel {
                    self.tune.wheel_on[hand] = Some(on_hand);
                } else {
                    self.tune.qm_on[hand] = Some(on_hand);
                }
                self.tune.write();
                self.tune_seen = std::fs::metadata(Tune::file()).and_then(|m| m.modified()).ok();
            }
            None => {}
        }
    }

    /// What VRChat's wheel of this hand rides: the hand, or the head where it is held before the eyes.
    fn wheel_carrier(&self, hand: usize, devices: &[Option<u32>; 2]) -> Option<u32> {
        if self.wheel_huds[hand].is_some() { Some(0) } else { devices[hand] }
    }

    /// Its plane from what it rides, and one of its units in metres.
    fn wheel_there(&self, hand: usize, size: f32) -> (Matrix34, f32) {
        match self.wheel_huds[hand] {
            Some(at) => (wheel_on_head(at, &self.tune), self.tune.hud_radius * size / 100.0),
            None => (self.tune.wheel(hand), self.tune.wheel_radius * size / 100.0),
        }
    }

    fn wheel_plane(&self, on: &Matrix34, hand: usize, size: f32) -> Plane {
        let (frame, unit) = self.wheel_there(hand, size);
        Plane { frame: space::compose(on, &frame), unit }
    }

    /// A turn of the overlay's loop.
    /// What its caches hold, in bytes ([`super::super::held_bytes`]).
    pub fn held_bytes(&self) -> Vec<(&'static str, u64)> {
        let mut held = self.panels.held_bytes();
        held.push(("VR keyboard", self.keyboard.held_bytes())); // i18n: not shown (a name in the memory record)
        held
    }

    /// Whether the camera scanner is active for this turn.
    pub fn qr_scanning(&self) -> bool {
        self.panels.facts.camera.qr != super::panels::CameraQr::Off
    }

    /// What was drawn since the last take, for the performance record: the egui passes of the parts and pages, and each part that handed SteamVR a
    /// new picture with how many. Both nothing while what shows is at rest.
    /// Whether an overlay of ours is up now, as SteamVR took it ([`ours_up`]).
    pub fn ours_up(&self) -> bool {
        ours_up(&self.sent) || self.keyboard.visible()
    }

    pub fn take_drawn(&mut self) -> (u64, Vec<(String, u32)>) {
        let mut zones: Vec<(String, u32)> = std::mem::take(&mut self.handed).into_iter().map(|(zone, n)| (format!("{zone:?}"), n)).collect();
        zones.sort();
        (self.panels.drawn.take(), zones)
    }

    /// The page painter panicked too often: the session is to end (verify2).
    pub fn painter_failed(&self) -> bool {
        self.panels.stage.painter.fatal()
    }

    pub(crate) fn input_reconnected(&mut self) {
        // A release belonging to the previous runtime must never open the Quick Menu.
        self.buttons = MenuButtons::default();
    }

    pub fn update(&mut self, mut cx: Cx<'_, '_>) -> Turn {
        self.closing_turn(&mut cx);
        let camera_opened=cx.snap.camera_open_said==Some(true) && self.camera_was!=Some(true);
        let held=cx.world_status.small_taken;
        let social = |vr: &Self| vr.last_shown && vr.panels.facts.sheet == Some(super::panels::Sheet::Social);
        let was_social = social(self);
        let before = (self.last_shown, self.panels.open_menu(), self.standalone.is_open(), self.buttons.open(), self.buttons.main_menu());
        let focus = (cx.in_game, cx.dashboard, self.headset_worn);
        let input = (cx.input_read, cx.actions.triggers(), self.block.blocked(), cx.actions.sticks_taken());
        let (walk, scroll) = menu_sticks(cx.snap.settings.walk_boost.hand);
        self.noted.menu_axes = [None; 2];
        let mut turn=self.update_inner(cx, walk, scroll);
        // The service hears that it is up, whatever closed or opened it: the avatar's Menu toggle, and whether to open it or put it away, go by that.
        self.panels.stands_alone = self.stands_open();
        self.panels.report_menu();
        turn.asks = std::mem::take(&mut self.before.asks);
        turn.clicked |= std::mem::take(&mut self.before.clicks);
        turn.wheel_thumb = self.before.wheel.map(|(hand, _)| hand);
        let after = (self.last_shown, self.panels.open_menu(), self.standalone.is_open(), self.buttons.open(), self.buttons.main_menu());
        if before != after {
            crate::mismatch::menu_event(&format!(
                "VR menu {before:?} -> {after:?} game/dashboard/worn {focus:?} down(L,R) {:?} hand {:?} age_ms {:?} {}", // i18n: not shown (diagnostics)
                self.buttons.down, self.buttons.last, self.buttons.began.map(|t| t.elapsed().as_millis()), self.buttons.why()
            ));
        }
        if was_social != social(self) && !cfg!(test) {
            // Distinguish a disappearing sheet from a dead process without logging a friend, world or message.
            super::super::vr_log::append("overlay-exits.log", Some(super::super::vr_log::ROTATE_AT),
                format!("{} Social visible={} panels={} sheet={:?} painter_failed={} menu={:?}->{:?} game/dashboard/worn={focus:?} read/triggers/blocked/taken={input:?} walk={walk} scroll={scroll} axesLR={:?} menu_downLR={:?} last_press_ms={:?} last_menu_reason={}\n", // i18n: not shown (local exit journal)
                    orbiters_core::now_utc_iso(), social(self), self.last_shown, self.panels.facts.sheet, self.painter_failed(),
                    before.3, after.3, self.noted.menu_axes, self.buttons.down, self.buttons.began.map(|t| t.elapsed().as_millis()), self.buttons.why()));
        }
        if camera_opened { camera_takeover_view(&mut turn,&mut self.showed_view,held); }
        turn
    }

    pub(in crate::overlay) fn space_card_up(&self) -> bool {
        self.space_card.active()
    }

    /// The play space's card, where no menu is in the way.
    fn play_space_card(&mut self, cx: &mut Cx<'_, '_>, menus: bool) {
        let clear = hand_screen::View::current(self.headset_worn, &self.buttons, menus, cx.dashboard).clear();
        let key = self.key.clone();
        let beams = self.space_card.turn(cx, &key, clear);
        let any = beams.iter().any(Option::is_some);
        if clear && (any || self.card_lasers_on) {
            for (hand, beam) in beams.into_iter().enumerate() {
                if beam.is_some() || !self.hand_lasers_on {
                    self.lasers.update(cx.overlay, cx.presenter, hand, beam);
                }
            }
        }
        self.card_lasers_on = any && clear;
    }

    // Run once per turn after resolving the menus. The session, including its
    // end notification, still advances behind a dialog or while unworn.
    fn hand_players(&mut self, cx: &mut Cx<'_, '_>, menus: bool) {
        let mut aims: Vec<hand_eyes::Aim> = self.hand.aim(cx.snap).into_iter().collect();
        if !self.hand.open() {
            // Other broadcasts cannot play while ours is open. Do not keep
            // reading the game at video rate just because one is listed.
            aims.extend(self.hand_watch.aims(cx.snap));
        }
        self.hand_eyes.turn(cx, &aims, self.tune.camera_window_share, self.tune.camera_window_moved, !self.hand.open());
        let around = cx.snap.n4n0.around.as_ref().is_some_and(|a| !a.nearby.is_empty());
        if self.hand.open() || self.hand_beams || around || self.hand_watch.active() {
            let key = self.key.clone();
            // SteamVR cannot put a texture behind a dialog drawn in the game.
            let view = hand_screen::View::current(self.headset_worn, &self.buttons, menus, cx.dashboard);
            let menus_up = !view.clear();
            let ours = self.hand.open();
            let mine = self.hand.turn(cx, &key, &self.hand_eyes, view);
            let theirs = if ours && !self.hand_watch.active() { [None, None] }
                else { self.hand_watch.turn(cx, &key, &self.hand_eyes, ours, menus_up) };
            let beams = if ours { mine } else { theirs };
            // Orbiters' menus up, the lasers are theirs.
            let any = beams.iter().any(Option::is_some);
            if !menus_up && (any || self.hand_lasers_on) {
                for hand in 0..2 {
                    self.lasers.update(cx.overlay, cx.presenter, hand, beams[hand]);
                }
            }
            self.hand_lasers_on = any && !menus_up;
            self.hand_beams = self.hand.open() || self.hand_watch.active();
        }
    }

    fn update_inner(&mut self, mut cx: Cx<'_, '_>, walk: usize, scroll: usize) -> Turn {
        // Drain even on a dashboard or loading frame. Its presses must never appear after returning.
        let menu_reads = cx.actions.menu_reads();
        let now = Instant::now();
        // A let-go that earned an action runs it at this turn, whatever became of the menus since (verify-vr).
        self.panels.run_pending(cx.snap);
        // The hand player (batch 1214): asked from the menus, it plays here whether they are up or not.
        if let Some(instance) = self.hand.reconcile(cx.snap, cx.overlay, cx.backend) {
            self.hand_eyes.invalidate();
            if instance { self.hand_watch.reset(cx.overlay, cx.backend); }
        }
        if let Some((id, title)) = self.panels.hand_asked.take() {
            self.hand.play(&id, &title);
        }
        if self.panels.hand_close_asked {
            self.panels.hand_close_asked = false;
            self.hand.close(cx.overlay, cx.backend);
        }
        self.hand.sync_external(cx.snap);
        // Our card and those of the people around who play one: the eye looks for them all at once.
        // The VR sandbox's press inlet while Orbiters' menus are down (with them up, their turn reads it).
        if !self.last_shown {
            if let Some(name) = sandbox_press_asked() {
                // `notice <part>` (batch 1215): the world notice's `take`, `off` ("Don't show again") or `close`, as a laser let go on it
                // asks; the sandbox's laser cannot press the band either.
                match name.strip_prefix("notice ") {
                    Some(part) => sandbox_notice(part, cx.snap, cx.backend),
                    None => {
                        self.sandbox_press(&name, cx.snap);
                    }
                }
            }
        }
        let dt = now.duration_since(self.last_turn).as_secs_f32();
        self.last_turn = now;
        if self.camera_reopen.context(cx.snap.vrchat.world.world_id.as_deref(),cx.snap.vrchat.world.instance.as_deref(),cx.snap.vrchat.world.in_world && cx.snap.vrchat.running,cx.snap.vrchat.pid) {
            self.invalidate_camera_tracking();
        }
        let settings = cx.snap.settings.orbit;
        // The page's size chosen in Settings, in a headset (batch 1202 round 3).
        let page = settings.page_size(false);
        // (VRChat's loading room is no instance: ours stay until the person arrives in one, as the avatar does.)
        let own = cx.before;
        if own.is_none() && self.before.was {
            self.leave_before(&mut cx);
        }
        self.before.was = own.is_some();
        if std::mem::take(&mut self.room) {
            (self.standalone_ask, self.on_page, self.keeps_page) = (None, None, false);
            self.standalone.close();
            if !self.panels.is_empty() || self.panels.sheet_open() {
                self.panels.close_sheet();
            }
            if own.is_some() {
                self.buttons.reset_because("VRChat is being started from it"); // i18n: not shown (a menu mismatch report's line)
            }
        }
        // The menu this page was opened round has just been switched off on it: the page goes on by itself, before the person. Without that the press
        // that turned it off would also have taken away the switch to turn it back on (batch 1304).
        if self.panels.chooses_menus() && !self.standalone.is_open() && self.panels.open_menu().is_some_and(|menu| menu != Around::Camera) && switched_off(self.buttons.open(), &settings) {
            self.ask_standalone(super::standalone::Ask::Open);
            self.keeps_page = true;
        }
        // Our own Quick Menu closed: the next one opens with its page again. Here, in every turn: with no menu up none comes as far as the menus, and
        // the next opening, taken for the one before, had no page and closed itself.
        if own.is_none() || !matches!(self.buttons.open(), Open::QuickMenu(_)) {
            self.before.homed = false;
            if let Some((since, sheet)) = self.before.since.take() {
                super::super::vr_log::line(&format!("our quick menu: closed after {:.1} s, on {sheet:?}", since.elapsed().as_secs_f32())); // i18n: not shown (a log's line)
            }
        }
        // Our own menus are at the same two places as what goes round VRChat's, so by the same switches (batch 1304). With both off a menu button is
        // nothing of ours: only lining up, which was begun from a page, still needs the hands.
        let wanted = settings.any_in_vr() && (own.is_some() || cx.snap.vrchat.running) || own.is_some() && self.before.lining_up.is_some();
        let stands_somewhere = cx.in_game || own.is_some();
        // The menu buttons open menus: VRChat's with ours round them, or ours alone. Another game's buttons are its own.
        let follows = wanted && stands_somewhere && !cx.elsewhere;
        // Asked for by itself it needs neither: over another game, and with nothing of ours round VRChat's menus.
        let called = stands_somewhere && (self.standalone_ask.is_some() || self.standalone.is_open() || self.panels.page_from_view());
        // VRChat's camera has its own switch: its tools come with nothing of ours round the menus as well, from VRChat's word (OSC) that it is open.
        // One more turn once it is closed lets them go as they always do.
        let camera_alone = own.is_none() && cx.in_game && !cx.elsewhere && cx.snap.vrchat.running && settings.camera_tiles && (cx.snap.camera_open_said == Some(true) || self.camera_was == Some(true));
        // The parts of menus that closed are kept for a while; with no menu up nothing else comes by to let them go.
        self.panels.let_go(now);
        let gate = [settings.any_in_vr(), cx.snap.vrchat.running, cx.snap.vrchat.world.in_world, cx.in_game, cx.dashboard, follows && !cx.dashboard];
        if self.gate_said != Some(gate) {
            self.gate_said = Some(gate);
            crate::mismatch::menu_event(&format!("VR menu focus game {} dashboard {} worn {} enabled {}", cx.in_game, cx.dashboard, self.headset_worn, wanted)); // i18n: not shown (diagnostics)
            super::super::vr_log::line(&format!(
                "panels: {} (menus on in Settings {}, VRChat running {} as {:?}, in a world {}, its scene in front {}, SteamVR's dashboard up {})", // i18n: not shown (diagnostics)
                if gate[5] { "may show" } else { "all off" }, // i18n: not shown (diagnostics)
                gate[0],
                gate[1],
                cx.snap.vrchat.pid,
                gate[2],
                gate[3],
                gate[4]
            )); // i18n: not shown (a log's line)
        }
        if !self.headset_worn || cx.dashboard || !(follows || called || camera_alone) {
            self.leave_lining_up();
            self.before.wheel = None;
            self.hand_players(&mut cx, self.last_shown);
            self.play_space_card(&mut cx, self.last_shown);
            self.standalone.close();
            let suspended = wanted && cx.in_game && (!self.headset_worn || cx.dashboard);
            if !suspended { self.qm_check.stop(); }
            if let Some(held) = menu_reads.levels() {
                self.buttons.down = held;
            }
            // (While VRChat loads, what was asked waits a moment for the instance.)
            if !self.headset_worn || cx.dashboard || self.standalone_asked.elapsed() > ASK_WAITS {
                (self.standalone_ask, self.on_page, self.keeps_page) = (None, None, false);
            }
            // Free at once, whatever is held.
            if self.last_shown || self.block.blocked() != [false; 2] || self.grip_block.blocked() != [false; 2] {
                self.close(&mut cx, false);
            }
            self.camera_search = CameraSearch::default();
            self.camera_pause(&mut cx);
            if !suspended {
                self.buttons.reset_because(if !wanted { "turned off, or VRChat not running" } else if cx.dashboard { "SteamVR's dashboard is up" } else if cx.elsewhere { "another game has the scene" } else { "VRChat shows no scene (loading)" }); // i18n: not shown (a menu mismatch report's line)
            }
            crate::mismatch::note_change("decide: taken as open, and why", &mut self.noted.open, (self.buttons.open(), self.buttons.why())); // i18n: not shown (a menu mismatch report's line)
            self.stuck.beat(false);
            self.maybe_evict_idle(&mut cx, now);
            return Turn::default();
        }
        if self.told.is_none() || !self.overrides_asked {
            self.overrides(&cx);
        }
        // A new instance: whatever was open went with the last.
        if cx.snap.vrchat.world.instance.as_deref() != self.instance.as_deref() {
            let instance = cx.snap.vrchat.world.instance.clone();
            crate::mismatch::note("vrchat: instance changed", || format!("world {:?}", instance.as_deref().map(|i| i.split(':').next().unwrap_or_default()))); // i18n: not shown (a menu mismatch report's line)
            self.instance = instance;
            self.camera_search = CameraSearch::default();
            self.buttons.reset_because("a new instance"); // i18n: not shown (a menu mismatch report's line)
        }
        if now.duration_since(self.tune_read) >= Duration::from_secs(5) {
            self.tune_read = now;
            self.wheel_fractions = action_menu_sizes();
            self.wheel_huds = action_menu_huds();
            let seen = std::fs::metadata(Tune::file()).and_then(|m| m.modified()).ok();
            if seen != self.tune_seen {
                self.tune_seen = seen;
                self.tune = Tune::read().unwrap_or_default();
            }
            // VRChat's own switch for its wheel on a held menu button, for the controllers in hand (read as its turning setting is).
            let controller = [ControllerRole::RightHand, ControllerRole::LeftHand].into_iter().find_map(|role| cx.steamvr.controller_index(role).and_then(|d| cx.steamvr.string_property(d, vr::prop::CONTROLLER_TYPE)));
            self.hold_opens_wheel = controller.as_deref().and_then(vrchat_hold_opens_wheel).unwrap_or(true);
            self.double_tap = vrchat_double_tap_main_menu().unwrap_or(false);
            self.before.flick = vrchat_flick_chooses();
            // The headset's frame: two presses within one are one to VRChat, which renders at its rate.
            if let Some(hz) = cx.steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY) {
                self.buttons.set_frame(hz);
            }
        }
        // (Its Main Menu has nothing of ours in its place.)
        let rule = (settings.wheel_hold(), self.hold_opens_wheel, self.double_tap && own.is_none());
        if self.rule_noted != Some(rule) {
            self.rule_noted = Some(rule);
            super::super::vr_log::line(&format!("buttons: the wheel after {} ms held, VRChat opens it on a hold: {}, its Main Menu on a double tap: {}", rule.0.as_millis(), rule.1, rule.2)); // i18n: not shown (a log's line)
        }
        self.buttons.set_rule(rule.0, rule.1, rule.2);
        if let Some(worn) = own {
            self.before_turn(&mut cx, worn, &menu_reads);
        } else if follows {
        // VRChat's Main Menu, as its log says (a Quick Menu button, a double press, a binding of its own opened it): the Quick Menu is not what shows.
        // Read here five times a second, or from the app's own reading of the log, once a second, until that has caught up.
        let quick = self.menu_log.read(cx.snap.vrchat.world.log_file.as_deref(), now);
        let world = &cx.snap.vrchat.world;
        let (said, held) = quick.as_ref().map_or((&world.main_menu, &world.held_still), |q| (&q.main_menu, &q.held_still));
        let (said_after, held_after) = quick.as_ref().map_or((None, None), |q| (q.main_menu_after, q.held_still_after));
        if self.main_menu_changes != Some(said.changes) {
            let first = self.main_menu_changes.is_none();
            self.main_menu_changes = Some(said.changes);
            let until = log_line_end(said.at, said_after, now);
            crate::mismatch::note("vrchat: Main Menu up (its log)", || format!("{} {}", said.up(), if first { "(as found)" } else { "" })); // i18n: not shown (a menu mismatch report's line)
            super::super::vr_log::line(&format!("buttons: VRChat's log says its Main Menu is {}, taken as {:?}", if said.up() { "up" } else { "closed" }, self.buttons.open())); // i18n: not shown (a log's line)
            // A named page gone with the player still held: it went to a page the log does not name (Avatars).
            if said.up() || !self.buttons.held_for_menu() {
                self.buttons.main_menu_said(said.up(), until);
            }
        }
        // Up on whatever page, it holds the player still (its camera flying does too, and is told apart).
        if self.held_still_changes != Some(held.changes) {
            let first = self.held_still_changes.is_none();
            self.held_still_changes = Some(held.changes);
            let menu = self.buttons.held_still_said(held.still, log_line_end(held.at, held_after, now), said.up());
            crate::mismatch::note("vrchat: holds the player still (its log)", || format!("{}, its camera flying {}, for its Main Menu {menu} {}", held.still, held.flying, if first { "(as found)" } else { "" })); // i18n: not shown (a menu mismatch report's line)
            super::super::vr_log::line(&format!("buttons: VRChat's log says the player is held still: {}, by its camera {}, for its Main Menu {menu}, taken as {:?}", held.still, held.flying, self.buttons.open())); // i18n: not shown (a log's line)
        }
        if said.up() && held.still {
            self.buttons.held_still_by_word();
        }
        self.buttons.main_menu_still(said.up() || self.buttons.held_for_menu(), now);
        let tells = quick.is_some() && held.changes > 0 && !held.still && !held.flying && !said.up();
        self.buttons.log_silent(tells, now);
        self.ghost.told(said.up() || self.buttons.held_for_menu(), tells, now);
        }
        let free = self.aligning.is_none() && !cx.actions.sticks_taken()[walk];
        if !follows {
            // (One begun this turn, from the page: the next one follows it.)
            if own.is_none() || cx.elsewhere {
                self.leave_lining_up();
            }
            self.camera_search = CameraSearch::default();
            if let Some(held) = menu_reads.levels() {
                self.buttons.down = held;
            }
            if self.buttons.open() != Open::Closed {
                self.buttons.reset_because("only the menu asked for by itself shows here"); // i18n: not shown (a menu mismatch report's line)
            }
        }
        // Lining up has the buttons to itself. And nobody walks before there is a world: our own Quick Menu stays whatever the stick does.
        if follows && self.before.lining_up.is_none() {
            self.noted.menu_axes = menu_reads.apply(&mut self.buttons, (free && own.is_none()).then_some(walk), |down| {
                crate::mismatch::note_change("input: menu buttons [left, right]", &mut self.noted.down, down); // i18n: not shown (a menu mismatch report's line)
            });
        }
        // Our own menu where the person has nothing of ours does not open. Its button's press is let go whole: its release opens nothing either.
        if own.is_some() && switched_off(self.buttons.open(), &settings) {
            self.buttons.reset_because("that menu of ours is off in Settings"); // i18n: not shown (a menu mismatch report's line)
        }
        if cx.input_read && follows && own.is_none() {
            if crate::mismatch::on() {
                crate::mismatch::note_change("input: triggers [left, right]", &mut self.noted.triggers, cx.actions.triggers()); // i18n: not shown (a menu mismatch report's line)
            }
            let qm_needs_stick = settings.around_quick_menu() && matches!(self.buttons.open(), Open::QuickMenu(_))
                && !self.buttons.said_by_person && !self.buttons.pressing() && self.aligning.is_none();
            if crate::mismatch::on() || qm_needs_stick {
                let pads = *cx.pads.get_or_insert_with(|| cx.actions.sticks(cx.steamvr));
                let stick = pads.map_or(0.0, |pads| pads.sticks[walk].x.hypot(pads.sticks[walk].y));
                if crate::mismatch::on() {
                    crate::mismatch::note_change("input: walking stick (hand, twentieths, free)", &mut self.noted.stick, (walk, (stick * 20.0).round() as i32, free)); // i18n: not shown (a menu mismatch report's line)
                }
                // Turning, a very light push, or speed reported over OSC (including a jump)
                // need not mean the menu closed. Check its tabs rather than guessing.
                if qm_needs_stick {
                    let turning = !cx.actions.sticks_taken()[scroll] && pads.is_some_and(|p| p.sticks[scroll].x.abs() > 0.5);
                    let moving = cx.snap.osc.receiving && cx.snap.vrchat.motion.is_some_and(|m| m.speed > 0.15 && m.speed_at_ms.is_some());
                    self.qm_check.motion(now, turning || moving || (free && stick > orbiters_translate::motion::STICK_REST));
                }
            }
        }
        // VRChat's wheel goes when its camera opens.
        let camera = cx.snap.camera_open_said.filter(|_| (follows || camera_alone) && own.is_none());
        crate::mismatch::note_change("vrchat: camera open (OSC)", &mut self.noted.camera, camera); // i18n: not shown (a menu mismatch report's line)
        let camera_just_opened = camera == Some(true) && self.camera_was != Some(true);
        if camera_just_opened {
            self.buttons.camera_opened();
            self.panels.close_sheet();
        }
        self.camera_was = camera;
        // What the person put away with "Menu should be off" around VRChat's camera comes back when OSC says another thing of its camera.
        if self.camera_said_off.is_some_and(|said| said != camera) {
            self.camera_said_off = None;
        }
        if follows && own.is_none() && (settings.around_quick_menu() || matches!(self.buttons.open(), Open::Wheel(_)) || matches!(self.qm_taken, Open::Wheel(_))) {
            if dt >= 0.1 && !self.buttons.said_by_person && !self.buttons.main_menu() && !self.buttons.pressing() && self.buttons.last_hand().is_some() {
                self.qm_check.after_hitch(now, matches!(self.buttons.open(), Open::QuickMenu(_)));
            }
            self.quick_menu_looks(&cx, now);
        }
        // VRChat moved the player by itself (Go Home, a join, a rejoin; a Respawn from its Quick Menu, a seat): each in its log's order, at its own time,
        // after this turn's presses and clicks (MenuButtons::vrchat_moved_player).
        let moves = &cx.snap.vrchat.world.moves;
        let seen = match self.moves_seen {
            None => moves.count,
            // Another log (VRChat started again): all of its own.
            Some(n) if n > moves.count => 0,
            Some(n) => n,
        };
        for m in moves.after(seen).filter(|_| own.is_none()) {
            let was = self.buttons.open();
            let taken = self.buttons.vrchat_moved_player(log_second_end(m.at, now), m.room, now);
            let what = if m.room { "left or joined a room" } else { "set its seated play mode (a Respawn, a spawn, a seat)" }; // i18n: not shown (a log's line)
            let how = match taken {
                Some(at) => format!("taken {} ms ago", now.saturating_duration_since(at).as_millis()), // i18n: not shown (a log's line)
                None if m.room => "older than what is kept: let be".to_owned(), // i18n: not shown (a log's line)
                None => "no click on VRChat's Quick Menu's panel before it: a seat or a spawn, let be".to_owned(), // i18n: not shown (a log's line)
            };
            crate::mismatch::note("vrchat: moved the player (its log)", || format!("{what}, {how}: {was:?} -> {:?}", self.buttons.open())); // i18n: not shown (a menu mismatch report's line)
            super::super::vr_log::line(&format!("buttons: VRChat's log says it {what}, {how}: {was:?} -> {:?} ({})", self.buttons.open(), self.buttons.why())); // i18n: not shown (a log's line)
        }
        self.moves_seen = Some(moves.count);
        let open = self.buttons.open();
        crate::mismatch::note_change("decide: taken as open, and why", &mut self.noted.open, (open, self.buttons.why())); // i18n: not shown (a menu mismatch report's line)
        // VRChat's camera panel, seen on its window while it says its camera is open, with neither of its menus up.
        // Looked for even with a menu up: VRChat's camera is opened from one, and what follows the buttons may still say it is open.
        if self.camera_grab_reposition != settings.camera_grab_reposition {
            self.camera_grab_reposition = settings.camera_grab_reposition;
            self.camera_grab_window = Default::default();
            self.camera_reckon.end_verification();
        }
        if self.panels.take_camera_dismissal() && (camera == Some(true) || self.camera_search.active(now)) && !camera_just_opened {
            self.camera_said_off = Some(camera);
            super::super::vr_log::line("camera tools dismissed until the next opening"); // i18n: not shown (diagnostics)
        }
        // A wheel may have closed because Camera was selected. A disappearing
        // wheel alone says nothing about that choice. With no OSC, briefly
        // look for the actual panel using the existing camera reader.
        // What the eye's picture says of the wheel serves only this search: our ring follows the hold as VRChat times it ([`WheelCheck`]).
        let eye_sees_wheel = matches!(open, Open::Wheel(_)) && (own.is_some() || self.buttons.said_by_person || self.wheel_check.visible(now));
        if matches!(open, Open::Wheel(_)) && !eye_sees_wheel && self.wheel_check.lost(now) {
            self.camera_search.begin(now);
        }
        if camera.is_some() || !settings.camera_tiles || self.camera_said_off.is_some() || self.buttons.main_menu() || eye_sees_wheel {
            self.camera_search = CameraSearch::default();
        }
        let searching = self.camera_search.active(now);
        let camera_wanted = settings.camera_tiles && camera == Some(true) && self.camera_said_off.is_none();
        if !camera_wanted || camera_just_opened {
            self.shutter = Shutter::default();
            self.camera_roll = CameraRoll::default();
        }
        if camera_wanted && cx.input_read {
            let samples = cx.actions.camera_trigger_samples(cx.steamvr);
            let free = samples.map(|s| s.map(|s| s.down && s.since.is_none()));
            self.shutter.observe(cx.actions.shutter_pulls(cx.steamvr), free);
            let was = self.shutter.quiet();
            self.shutter.pictures(cx.snap.vrchat.world.pictures_taken, now);
            if was && !self.shutter.quiet() {
                super::super::vr_log::line("camera marks allowed again: the shutter is over"); // i18n: not shown (diagnostics)
            }
            if self.shutter.quiet() {
                if let Some(status) = camera_marks_withdrawn(self.told.as_ref()) {
                    cx.backend.orbit_status(status.clone());
                    self.told = Some(status);
                    super::super::vr_log::line("camera marks off for shutter"); // i18n: not shown (diagnostics)
                }
            }
        }
        self.camera_lookers_retired.retain(|looker| !looker.stopped());
        self.camera_spotters_retired.retain(|spotter| !spotter.finished());
        // The picture is read only when the person turned that on; in the sandbox it is read anyway, as the ground truth the reckoning is
        // measured against (camera-truth.jsonl), and the reckoning still places the tools.
        let camera_sandbox = crate::steamvr_start::sandbox_test_app();
        if !camera_wanted || camera_just_opened || (settings.camera_pattern && self.camera_keeping) {
            self.camera_grab_window = Default::default();
            self.camera_measuring = Measuring::default();
            self.retire_spotter();
            self.camera_stereo_sighting = None;
            // Lining up ends with the camera, and nothing of it is kept (Done keeps it).
            self.camera_drag = None;
            self.camera_lining = false;
            self.panels.end_line_up();
            self.camera_reposition.cancel();
            self.camera_reposition_ease = None;
            self.camera_keeping = false;
            self.camera_keeper.clear();
            self.retire_looker();
        }
        // At each opening the picture is read a moment, to measure where VRChat laid its panel (Request 18).
        let camera_measure = camera_wanted && !settings.camera_pattern && self.camera_measuring.looking();
        let camera_read = searching || (camera_wanted && (settings.camera_pattern || camera_sandbox || camera_measure));
        self.camera_retired.retain_mut(|watch| {
            if watch.finished() { watch.finish(); false } else { true }
        });
        // VRChat's wrists, from the controller's process, while they are fresh.
        for hand in 0..2 {
            if let Some(pose) = cx.snap.vrchat_wrists[hand].filter(|_| orbiters_core::clock::now_ns().saturating_sub(cx.snap.vrchat_wrists_ns[hand]) < 500_000_000) {
                super::camera_reckon::wrist_said(hand, pose);
            }
        }
        // VRChat's pose of its camera, from the controller's process (`camera_reckon::Resync`).
        super::camera_reckon::camera_pose_said(cx.snap.vrchat_camera_pose, cx.snap.vrchat_camera_pose_ns, super::camera_reckon::PoseOptions { smooth: cx.snap.vrchat_camera_smooth, level: cx.snap.vrchat_camera_level });
        if camera_wanted && self.camera_reckon.opened() && cx.input_read {
            // A stick pushed may move VRChat's world under the room (walking, turning): what was learnt of how it lies is no longer sure.
            let pushed = cx.pads.get_or_insert_with(|| cx.actions.sticks(cx.steamvr)).is_some_and(|pads| pads.sticks.iter().any(|s| s.x.hypot(s.y) > 0.2));
            // VRChat's own word that its player moves (`Velocity*`, `AngularY`), from the controller's process.
            let said = cx.snap.vrchat_world_moved_ns > self.camera_world_moved_seen_ns && orbiters_core::clock::now_ns().saturating_sub(cx.snap.vrchat_world_moved_ns) < 500_000_000;
            self.camera_world_moved_seen_ns = self.camera_world_moved_seen_ns.max(cx.snap.vrchat_world_moved_ns);
            // Only the sticks move VRChat's world under the room for certain: VRChat says its player moves for room-scale steps and head turns
            // too, which leave its world where it was (batch 1227 D: that wiped all the resync had gathered at every look about). VRChat's word
            // alone only lets a jumping pose move the world rather than the copy (`Resync::vrchat_moving`).
            if pushed {
                self.camera_resync.world_moving(Instant::now() + Duration::from_millis(400));
            }
            if said {
                self.camera_resync.vrchat_moving(Instant::now() + Duration::from_millis(400));
            }
            if pushed || said {
                self.camera_session.event(Instant::now(), if pushed { "stick" } else { "vrchat_moves" }, None, None); // i18n: not shown (a record's field)
            }
            if pushed {
                self.camera_resync.locomotion_moving(Instant::now() + Duration::from_millis(400));
            }
            if let Some(height) = cx.snap.vrchat_eye_height {
                self.camera_resync.eye_height(height, Instant::now());
            }
        }
        self.camera_eye = cx.snap.vrchat_eye_height.filter(|h| h.is_finite() && *h > 0.05);
        if !camera_wanted || camera_just_opened {
            self.camera_reckon.clear();
            self.camera_resync = Default::default();
            self.camera_resync_unlearnt_said = 0;
            // A sighting from before this opening says nothing of this panel (camera4/m2 compared against one 2 minutes old).
            self.camera_sighting = None;
        }
        // The lens flies apart from the panel (N4N0's flight for a 3D capture, VRChat's own Flying): its pose is no word of the panel (batch 1235).
        if lens_flies(cx.snap) {
            self.camera_resync.lens_away(Instant::now() + super::camera_reckon::LENS_LANDS);
        }
        if camera_read != self.camera_watch.is_some() {
            if let Some(watch) = self.camera_watch.take() {
                watch.stop();
                self.camera_retired.push(watch);
            }
            self.camera_watch = camera_read.then(|| {
                let mirror = if self.tune.camera_use_window { None } else { cx.steamvr.compositor().ok().map(|c| c.mirror_source()) };
                CameraWatch::start(super::camera_frames::From { mirror, adapter: cx.steamvr.dxgi_adapter_index(), keep_frames: self.tune.camera_keep_frames })
            });
            self.camera_follow.clear();
            self.camera_exclusion.clear();
            self.camera_measured_width=None;
            self.camera_epoch=now;
            self.camera_seen = None;
            self.camera_looks = 0;
            self.camera_side = camera_track::Side::Left;
            self.camera_panel_seen_ns = None;
            self.camera_stereo_at = None;
        }
        self.camera_worn_marks = cx.snap.worn_marks == Some(true);
        self.camera_local_user = cx.snap.camera_local_user;
        // A deliberate request to line up again starts a fresh measurement.
        if self.panels.reposition_asked && !self.shutter.pulling.contains(&true) { self.shutter.latched = false; }
        self.camera_capture_busy = self.shutter.quiet() || !matches!(cx.snap.capture.state, crate::state::CaptureState::Idle) || cx.snap.n4n0.photo_countdown.is_some();
        // Another avatar worn while the camera is open: what the last one's marks told (its way up) says nothing of this one's.
        if self.camera_avatar_seen.as_deref() != cx.snap.n4n0.avatar_id.as_deref() {
            if self.camera_avatar_seen.is_some() {
                self.camera_reposition.forget();
                self.camera_keeper.clear();
            }
            self.camera_avatar_seen = cx.snap.n4n0.avatar_id.clone();
        }
        if self.camera_worn_marks_said != cx.snap.worn_marks {
            super::super::vr_log::line(&format!("camera reposition: VRChat says the avatar worn has N4N0's camera marks: {:?}", cx.snap.worn_marks)); // i18n: not shown (diagnostics)
            self.camera_worn_marks_said = cx.snap.worn_marks;
        }
        // Set again by the reckoning's turn when it carries the held camera (batch 1227 B).
        self.camera_carrier = None;
        let camera_plane = if searching {
            // A settled fit, confirmed from both eyes. Never establish an OSC
            // camera state, send marks or place by dead reckoning from this.
            let plane = self.camera_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, now, dt, false);
            if plane.is_some() {
                if let Open::Wheel(hand) = open {
                    self.buttons.wheel_gone(hand);
                }
            }
            plane
        } else if !camera_wanted { None } else if settings.camera_pattern {
            self.camera_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, now, dt, false)
        } else {
            if camera_sandbox || camera_measure {
                // Read for its sightings only: the side and the gap of the tools stay the reckoning's.
                let (side, clearance) = (self.camera_side, self.camera_clearance);
                let _ = self.camera_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, now, dt, true);
                if !camera_sandbox {
                    (self.camera_side, self.camera_clearance) = (side, clearance);
                }
            }
            self.camera_reckon_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, cx.vsync, cx.snap.settings.orbit.camera_frame_clock, camera_wanted, camera_sandbox, cx.snap.n4n0.avatar_id.as_deref())
        };
        self.camera_paused = false;
        // Camera status changes independently of SteamVR's one-time input override setup (avoid cloning OrbitStatus every idle frame).
        let camera_provisional = camera_wanted && (self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured());
        let camera_scale_measured = self.camera_scale_measured();
        let camera_marks = (self.camera_reposition.wants_marks() || self.camera_keeping) && !self.camera_capture_busy;
        let camera_note = self.camera_note(cx.snap);
        let status_changed = match self.told.as_ref() {
            Some(prev) => {
                prev.camera_note != camera_note
                    || prev.camera_provisional != camera_provisional
                    || prev.camera_panel_seen_ns != self.camera_panel_seen_ns
                    || prev.camera_scale_measured != camera_scale_measured
                    || prev.camera_marks != camera_marks
            }
            None => true,
        };
        if status_changed {
            let mut status = self.told.clone().unwrap_or_default();
            status.camera_note = camera_note;
            status.camera_provisional = camera_provisional;
            status.camera_panel_seen_ns = self.camera_panel_seen_ns;
            status.camera_scale_measured = camera_scale_measured;
            status.camera_marks = camera_marks;
            cx.backend.orbit_status(status.clone());
            self.told = Some(status);
        }
        // How far the head and the hands go while a 3D picture's camera flies, said at its end (Enzo 2026-12-03: hold still for the whole capture). Read
        // whatever is up, since the camera's tools may not show during the flight.
        let flying = cx.snap.capture.photo_3d && !matches!(cx.snap.capture.state, crate::state::CaptureState::Idle);
        if flying || self.panels.stillness.during() {
            let mut tracked = [Pose::default(); MAX_DEVICES];
            cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut tracked);
            let at = |d: Option<u32>| d.filter(|&d| (d as usize) < MAX_DEVICES && tracked[d as usize].pose_is_valid).map(|d| {
                let m = &tracked[d as usize].device_to_absolute.m;
                [m[0][3], m[1][3], m[2][3]]
            });
            let points = [at(Some(0)), at(cx.steamvr.controller_index(ControllerRole::LeftHand)), at(cx.steamvr.controller_index(ControllerRole::RightHand))];
            self.panels.stillness.see(flying, points, cx.snap.vrchat_world_moved_ns);
        }
        // The standalone menu (batch 1202 round 3): placed from the head when asked, then fixed in the play space; placed again when far or
        // behind. While it is up, VRChat's own menus do not move it and nothing is laid around them as well.
        let page_stands = self.web_stands(camera_plane.is_some());
        self.standalone_carrier = None;
        // Fast walk, a drag or a turn of the play space carried the person's room since the last turn: what stands in it goes with them.
        use crate::overlay::room;
        let room = self.stands_in.standing(cx.prediction);
        let by = room::carried(&mut self.stood_in, room);
        if let Some(by) = by.as_ref() {
            self.keyboard.typed.carry(by);
            if let Some(plane) = self.takeover_plane.as_mut() {
                plane.frame = space::compose(by, &plane.frame);
            }
        }
        // (What stands in the room is told where the game's frame has it, or on the headset while the driver walks them: `overlay::room`.)
        let on_room = room::On::of(&self.stands_in, self.stands_in.head(cx.steamvr, cx.prediction));
        self.closing.stand(cx.overlay, by.as_ref(), on_room);
        self.lasers.dots_on(on_room);
        if let Some(room) = room.as_ref() {
            self.standalone.in_room(room);
        }
        self.keep_stand_size(&cx);
        if self.standalone_ask.is_some() || self.standalone.is_open() || page_stands {
            let mut eyes = [Pose::default(); MAX_DEVICES];
            cx.steamvr.predicted_poses(Universe::Standing, cx.prediction, &mut eyes);
            if eyes[0].pose_is_valid {
                let head = eyes[0].device_to_absolute;
                if page_stands && !self.web_stand {
                    self.web_stand = self.standalone.ask(super::standalone::Ask::Open, &head);
                    // Not the menu: no page of its own to open first.
                    self.standalone.homed = true;
                    super::super::vr_log::line("codes in view: a page opens on its own stand"); // i18n: not shown (a log's line)
                }
                if let Some(ask) = self.standalone_ask.take() {
                    let prior = self.standalone.is_open();
                    let opened = self.standalone.ask(ask, &head);
                    // Closed over VRChat's Quick Menu, its page does not go on as that menu's (batch 1235).
                    if prior && !self.standalone.is_open() {
                        self.panels.close_sheet();
                    }
                    crate::mismatch::menu_event(&format!("standalone menu {ask:?} prior {prior} opened {opened}")); // i18n: not shown (diagnostics)
                    super::super::vr_log::line(&format!("standalone menu: {ask:?} -> {}", if opened { "opened" } else if self.standalone.is_open() { "kept" } else { "closed" })); // i18n: not shown (a log's line)
                }
                // Held by a hand (batch 1202 round 4): where the controller carries it this frame, as predicted for the same moment as the head, nothing smoothed.
                let on = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && eyes[d as usize].pose_is_valid).map(|d| (d, eyes[d as usize].device_to_absolute)));
                let hands = on.map(|c| c.map(|(_, pose)| pose));
                if self.standalone.carry_in(hands, &head, dt) {
                    // Told on that controller: SteamVR moves it with the hand at the headset's own rate, where a place in the room is seen a third as often (batch 1237).
                    self.standalone_carrier = self.standalone.carrier(hands).and_then(|hand| on[hand]);
                }
                if self.standalone.follow_in(&head, Some(dt).filter(|_| !cx.snap.settings.reduce_motion)) {
                    super::super::vr_log::line("standalone menu: placed again in front (far, or behind)"); // i18n: not shown (a log's line)
                }
            }
        }
        let standalone = self.standalone.is_open();
        // The ring comes with VRChat's wheel, at the hold VRChat itself times, with no wait for the eye's picture (batch 1228: on a headset
        // where that picture never shows the wheel, the ring never came). A look able to see the wheel takes it away when it goes.
        // A code's page by itself shows as it does over the camera, with nothing else of the camera's or of a menu's.
        let menu = if self.web_stand { Some(Around::Camera) } else if own.is_some() && !standalone { own_menu(open) } else { menu_to_show(open, standalone, &settings, camera_plane.is_some() && self.camera_said_off.is_none()) };
        self.hand_players(&mut cx, menu.is_some() || self.last_shown);
        self.play_space_card(&mut cx, menu.is_some() || self.last_shown);
        // VRChat shows its Quick Menu and its camera together, and so do we (batch 1206, Enzo: "vrchat allows displaying both at the same time"):
        // the camera's tools join the Quick Menu's parts, each on its own plane. The wheel still shows alone, as VRChat closes it for its camera.
        let camera_too = menu == Some(Around::QuickMenu) && camera_plane.is_some() && self.camera_said_off.is_none();
        let camera_on = (menu == Some(Around::Camera) && !self.web_stand) || camera_too;
        if camera_plane.is_some() && !camera_on {
            self.camera_verdicts.hidden(format!("{open:?} is up")); // i18n: not shown (diagnostics)
        }
        self.camera_plane_now = camera_plane.filter(|_| camera_on);
        // The tools over the camera turn by quarter turns to stay upright as it is turned (batch 1218); above a hand they are upright already.
        let camera_roll = match self.camera_plane_now {
            Some(camera) => {
                self.camera_roll.held = self.camera_reckon.held_hand().is_some();
                self.camera_roll.step(&camera.frame, dt, cx.snap.settings.reduce_motion)
            }
            None => 0.0,
        };
        // Where the camera's tools float (batch 1206): over the camera, or above a hand.
        let tools_on = self.panels.camera_tools_on(cx.snap);
        if self.camera_tools_were != Some(tools_on) {
            // Each button flies from where it was to its new place (none with Reduce motion, nor the first time they show).
            let fly = !cx.snap.settings.reduce_motion && self.camera_tools_were.is_some() && !self.camera_parts_seen.is_empty();
            self.camera_flights = if fly { flights_for(&self.camera_parts_seen, now.duration_since(self.born).as_secs_f32()) } else { HashMap::new() };
            super::super::vr_log::line(&format!("camera tools: from {:?} to {tools_on:?}, {} parts fly (within {} ms), the rest placed", self.camera_tools_were, self.camera_flights.len(), (FLIGHTS_WITHIN_S * 1000.0) as u32)); // i18n: not shown (a log's line)
            self.camera_jelly.clear();
            self.camera_tools_were = Some(tools_on);
        }
        if menu.is_none() && self.panels.is_empty() {
            if self.last_shown {
                self.close(&mut cx, true);
            }
            self.stuck.beat(false);
            self.maybe_evict_idle(&mut cx, now);
            // A capture shown from these menus goes with them (Enzo). One shown from N4N0's own menu is not theirs to hide.
            let mut turn = Turn::default();
            // One taken in a hand is out of the menu's: it stays until Hide 3D.
            if self.showed_view && !cx.world_status.small_taken {
                self.showed_view = false;
                turn.worlds.push(super::super::worlds::Relayed::View(super::super::worlds::panel::Action::Hide));
            }
            return turn;
        }
        self.menus_closed_since = None;
        self.idle_evicted = false;
        let mut poses = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, cx.prediction, &mut poses);
        let head = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute);
        let device = |role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid);
        let devices = [device(ControllerRole::LeftHand), device(ControllerRole::RightHand)];
        let Some(head) = head else {
            // Lost the headset's pose: nothing to place by, nothing shown.
            self.close(&mut cx, false);
            self.stuck.beat(false);
            return Turn::default();
        };
        // The planes: the wheel rides its hand, the Quick Menu stays where it opened.
        if self.panels.open_menu() != menu {
            self.plane = None;
            self.takeover_plane = None;
            self.pointing_since = now;
        }
        let menu_size = match (menu, open) {
            (Some(Around::Wheel), Open::Wheel(hand)) if !standalone => wheel_scale(self.wheel_fractions[hand], settings.vr_size),
            _ => settings.vr_size,
        };
        // Whether the panels are held or placed is decided here, for their plane and for the keyboard of what is typed on them.
        let held = on_a_hand(menu, standalone);
        let plane = match (menu, open) {
            _ if standalone => self.standalone.frame().map(|frame| Plane { frame, unit: super::standalone::UNIT_M * settings.vr_size * self.standalone.size() }),
            (Some(Around::Wheel), Open::Wheel(hand)) => self.wheel_carrier(hand, &devices).map(|d| self.wheel_plane(&poses[d as usize].device_to_absolute, hand, menu_size)),
            // Where the camera is: camera-core's Follow settles a jump itself, every step checked clear of the camera's picture (Enzo, F19).
            (Some(Around::Camera), _) => camera_plane,
            (Some(Around::QuickMenu), Open::QuickMenu(hand)) if held => devices[hand].map(|d| quick_menu_plane(&poses[d as usize].device_to_absolute, hand, &self.tune, settings.vr_size)),
            _ => None,
        };
        // A hand out of tracking for a moment: the parts stay where it was.
        self.plane = plane.or(self.plane);
        let grips = if self.tune.align && cx.input_read { cx.actions.grabs(cx.steamvr) } else { [false; 2] };
        if !standalone {
            self.align(open, grips, &devices, &poses, menu_size);
        }
        // The Quick Menu's side tiles (wing or strip) are laid here whether or not a page is up: OWNER DECISION, they stay with a page open (Enzo, repeatedly, latest
        // 2026-11-13; AGENTS.md, "Owner decisions"). Do not filter them out for a sheet here or in `Panels::set_open`.
        let mut places: Vec<Placed> = match (menu, open) {
            _ if self.web_stand => page_places().to_vec(),
            // As around the right hand's Quick Menu: the wing on its right.
            _ if standalone => quick_menu_places(1),
            (Some(Around::QuickMenu), Open::QuickMenu(_)) if settings.layout == orbiters_core::settings::OrbitLayout::Strip => strip_places(),
            (Some(Around::QuickMenu), Open::QuickMenu(hand)) => quick_menu_places(hand),
            (Some(Around::Camera), _) => camera_places(self.camera_side == camera_track::Side::Right, tools_on),
            (Some(Around::Wheel), _) => Zone::around(Around::Wheel).iter().map(|z| wheel_place(*z)).collect(),
            (Some(m), _) => Zone::around(m).iter().map(|z| zones::in_units(*z)).collect(),
            (None, _) => Vec::new(),
        };
        // Here VRChat's wheel can close unseen: the ring has its own close.
        if menu == Some(Around::Wheel) && !self.panels.sheet_open() && own.is_none() {
            places.push(wheel_place(Zone::WheelHide));
        }
        if own.is_some() && !standalone {
            own_places(open, &mut places);
        }
        // With our own Quick Menu off, what it alone has (the mirror, calibrating, the VR settings) is under the menu asked for by itself.
        if own.is_some() && self.stands_open() && !settings.around_quick_menu() {
            own_places(Open::QuickMenu(1), &mut places);
        }
        if camera_too {
            places.extend(camera_places(self.camera_side == camera_track::Side::Right, tools_on));
        }
        // Above a hand (batch 1206): the cluster's plane rides that controller, facing the eyes; until the hand is seen, over the camera.
        let eye_positions = if self.camera_plane_now.is_none() { None } else {
            Some([vr::compositor::Eye::Left, vr::compositor::Eye::Right].map(|eye| space::position(&space::compose(&head, &cx.steamvr.eye_to_head(eye)))))
        };
        // One layout per hand, rigid above it (batch 1213, the owner: "the layout changes depending on the position of my hand ... it's
        // horrible to have the buttons jump everywhere"): no dock chosen by where the hand is against the camera's picture, no button pushed
        // out of the picture's view on its own.
        let hand_plane: Option<Plane> = tools_on.hand().zip(self.camera_plane_now).and_then(|(hand, camera)| {
            let device = devices[hand]?;
            camera_hand_plane(&poses[device as usize].device_to_absolute, &head, camera.unit)
        });
        // What the camera's tiles say lines up on their side; the column stands off by what the fit is unsure of. "Finding" only with Settings'
        // "Find the camera on screen" on (a power user's choice) and until a look placed them; N4N0's marks measuring at an opening say nothing
        // (owner, 2026-12-19: no calibration text in normal use).
        let (watching, panel_seen) = (self.camera_watch.is_some(), self.camera_panel_seen_ns.is_some());
        // Lining the tools up by hand (batch 1129 J): the round button among the tools, or Settings' power-user group; Done keeps where they are for
        // that avatar. Never offered by itself (owner, 2026-12-19: normal use asks for no calibration).
        if self.panels.take_line_up_done() {
            self.camera_drag = None;
            // Lined up anew: the tools are on it, no longer where they were dragged.
            if self.tools_drag.forget(orbiters_core::settings::CameraToolsOn::Camera) {
                self.save_tools();
            }
            use super::panels::LineUpResult;
            let avatar = self.camera_measuring.avatar.as_deref();
            // Kept at the avatar's size, and where VRChat's poses put the copy is learnt anew with it (batch 1227 D round 2).
            let eye = self.camera_eye;
            let result = self.camera_reckon.finish_line_up(self.before_line_up.take(), |fit| Self::save_camera_fit(avatar, fit.map(|f| crate::overlay::orbit::camera_reckon::Fit { eye_height_m: eye, osc_offset_m: None, ..f }), true));
            if matches!(result, LineUpResult::Saved | LineUpResult::ThisOpeningOnly) {
                self.camera_resync.undoubt();
                self.camera_measuring.offset_checked = false;
                self.camera_measuring.by_person = true;
                self.camera_fits_seen = super::camera_reckon::Fits::changed_since();
            }
            self.panels.line_up_said(result);
            super::super::vr_log::line(&format!("camera reckon: manual Done {result:?}")); // i18n: not shown (diagnostics)
        }
        if self.panels.take_line_up_reset() {
            self.camera_drag = None;
            let entry = self.before_line_up.take();
            self.reset_camera_line_up(true, camera_sandbox);
            // Opened by the controller alone, there is nothing to lay the tools by again: what this lining up moved is undone (Astra,
            // camera-layout-8 8: the dragged place stayed on screen after Reset).
            if self.camera_measuring.head.is_none() || self.camera_measuring.wrist.is_none() {
                if let Some(entry) = entry {
                    self.camera_reckon.restore_adjustment(entry);
                }
            }
        }
        let tools_shown = camera_on && !settings.camera_pattern;
        if tools_shown && self.camera_fits_looked.due(Duration::from_secs(1)) {
            self.camera_window_asked(camera_sandbox);
        }
        // Owner, 2026-12-19: normal use needs no calibration and shows nothing about it. The round Line up button is among the tools (as since
        // 0.3.12-dev.2), never offered in full by itself; VRChat's own word of its camera corrects the tools silently where it can
        // (`camera_resync`), and where it cannot they stay as they are: the parting is said in the log only.
        let drift = if self.camera_worn_marks { crate::overlay::orbit::camera_reckon::Drift::Unknown } else { self.camera_resync.drift(Instant::now()) };
        let off_vrchat = calibration_to_panels(&mut self.panels, CalibrationNow::new(&settings, self.camera_side == camera_track::Side::Right, watching, panel_seen, tools_shown, drift));
        if off_vrchat != self.camera_off_vrchat_said {
            self.camera_off_vrchat_said = off_vrchat;
            super::super::vr_log::line(&format!("camera resync: the tools {} VRChat's own word of its camera ({} poses heard, {} puts)", if off_vrchat { "part from" } else { "are back on" }, self.camera_resync.heard_count, self.camera_resync.puts)); // i18n: not shown (diagnostics)
        }
        let lining = self.panels.lining_up() && camera_on;
        // Where lining up found the tools is kept while it is under way, also while the wheel hides them: back on the camera, Done and its limit
        // still measure from there, not from the dragged place it hid at (Astra, camera-layout-8 3).
        if lining && self.before_line_up.is_none() {
            self.before_line_up = Some(self.camera_reckon.adjustment());
        } else if !self.panels.lining_up() {
            self.before_line_up = None;
        }
        self.camera_lining = lining;
        // Reposition where the eye's picture can be read (SteamVR's compositor gives it), not while lining up by hand.
        let reposition_offered = tools_shown && !self.camera_lining && !self.tune.camera_use_window && cx.steamvr.compositor().is_ok();
        if !reposition_offered && self.camera_reposition.is_measuring() {
            self.camera_reposition.cancel();
            self.retire_looker();
        }
        // Kept on the panel by the avatar's marks while what stands on the copy must stay on the panel: the camera's translations, a code's page.
        // Without N4N0's camera marks on the avatar worn the button says to update it (VRChat's outline alone failed every press on the owner's
        // computer, 2026-12-05): never a press that cannot work.
        let shown = self.camera_reposition.shown(now);
        let shown = super::camera_reposition::shown_with_marks(shown, cx.snap.worn_marks);
        self.panels.camera_reposition_state(reposition_offered.then_some(shown));
        // The QR code mode from its turning on, while it looks for a code (Astra 2026-12-06: only its decoded page asked for keeping, so the
        // camera carried while the code was looked for was not kept).
        let qr_looking = !matches!(cx.snap.camera_tools.qr, crate::controller::camera_tools::Qr::Off);
        self.camera_keep_wanted = super::camera_reposition::keep_wanted(reposition_offered, cx.snap.settings.translate.camera, self.panels.camera_page_up(), qr_looking);
        if !self.camera_lining {
            self.camera_drag = None;
        }
        // "Grab to drag" (batch 1235): the tools' plane is where they would stand, moved as the person dragged them; in a hand now, with it.
        self.tools_drag.asleep = self.camera_lining;
        let drag_on = if hand_plane.is_some() { tools_on } else { orbiters_core::settings::CameraToolsOn::Camera };
        let hands_at = devices.map(|d| d.map(|d| poses[d as usize].device_to_absolute));
        if let Some(base) = hand_plane.or(self.camera_plane_now) {
            self.tools_drag.follow(drag_on, &base.frame, hands_at);
        }
        self.panels.camera_dragging_state(self.tools_drag.grabbed().is_some());
        let hand_plane = hand_plane.map(|p| Plane { frame: self.tools_drag.placed(drag_on, &p.frame), unit: p.unit });
        // VRChat's picture as best known (what lies on it, and its own buttons), and the plane of the tools over it.
        let picture_plane = self.camera_plane_now.map(|p| Plane { frame: self.tools_drag.picture(&p.frame), unit: p.unit });
        let tools_plane = if hand_plane.is_some() { picture_plane } else { self.camera_plane_now.map(|p| Plane { frame: self.tools_drag.placed(drag_on, &p.frame), unit: p.unit }) };
        let believed_plane = self.camera_plane_now;
        let camera_for = move |zone: Zone| camera_plane_for(zone, believed_plane, picture_plane, tools_plane);
        if camera_on {
            camera_column_out(&mut places, self.camera_clearance, self.camera_side == camera_track::Side::Right, hand_plane.is_some());
            // While Reposition shows our markers (rigid on the camera's plane, `camera_placing`), they and what says so only: the round
            // buttons would cover a marker. The Quick Menu's parts beside stay. A press or burst by the avatar's marks alone hides nothing.
            if self.camera_reposition.frozen().is_some() {
                places.retain(|p| !Zone::CAMERA.contains(&p.zone) || matches!(p.zone, Zone::CameraPattern | Zone::CameraCaption));
            }
            if hand_plane.is_none() && self.panels.line_up_words_shown() {
                zones::caption_over_cluster(&mut places);
            } else if let Some(row) = self.panels.share_row_up().filter(|_| hand_plane.is_none()) {
                zones::caption_under_share(&mut places, row);
            }
        }
        // Beside VRChat's Quick Menu, none of the camera's parts lies over it or our side tiles (batch 1206): a part that would steps away until the
        // camera or the menu moves off.
        if let (true, Some(menu_plane)) = (camera_too, self.plane) {
            // Above a hand, the hand's layout stays whole (batch 1213): the hand is moved off the menu, not its buttons one by one.
            places.retain(|p| !Zone::CAMERA.contains(&p.zone) || (hand_plane.is_some() && on_the_hand(p.zone)) || !camera_for(p.zone).is_some_and(|camera| over_the_quick_menu(&camera_part_quad_rolled(p, &camera, camera_roll, hand_plane.as_ref(), &head, eye_positions), &menu_plane)));
        }
        // Explicit standalone request (watch or menu shortcut) leaves hidden mode before layout.
        if standalone && !self.standalone.homed {
            self.panels.unhide_for(menu);
        }
        // Hidden: only the way back, and nothing else, whatever VRChat's menu does.
        self.panels.way_back(menu, &mut places);
        self.panels.takeover_place = Some(sheet_place_at(Zone::Takeover, page));
        self.panels.back_place = Some(sheet_place_at(Zone::SheetBack, page));
        self.panels.view_taken = cx.world_status.small_taken;
        self.panels.set_stands(!held);
        self.panels.set_open(menu, places, cx.snap);
        // The standalone menu opens on All tools (before VRChat has an instance on Home, as our own Quick Menu does), and its page closed closes
        // it, after the presses below.
        if let Some(page) = self.on_page.take_if(|_| standalone) {
            self.panels.open_pane_ask(page, cx.snap);
            self.standalone.homed = true;
        }
        if standalone && std::mem::take(&mut self.keeps_page) {
            self.panels.open_menus_choice(cx.snap);
            self.standalone.homed = true;
        }
        if standalone && !self.standalone.homed {
            if own.is_some() {
                self.panels.open_launcher(cx.snap);
            } else {
                self.panels.open_all_tools(cx.snap);
            }
            self.standalone.homed = true;
        }
        if self.panels.is_empty() {
            self.close(&mut cx, true);
            self.stuck.beat(false);
            // A capture held in a hand with every menu down is a moment of its own.
            let held = if cx.world_status.small_taken { "no-menu small-taken" } else { "no-menu" };
            self.moments.see(cx.steamvr, held.to_string());
            return Turn::default();
        }
        // Our own Quick Menu is Home, the launcher (batch 1291; All tools until then): it opens with it, and goes with it.
        let own_quick_menu = own.is_some() && !standalone && matches!(open, Open::QuickMenu(_));
        if own_quick_menu && !self.before.homed {
            self.panels.open_launcher(cx.snap);
            self.before.since = Some((now, None));
        }
        self.before.homed = own_quick_menu;
        if let Some((_, sheet)) = self.before.since.as_mut() {
            *sheet = self.panels.facts.sheet;
        }
        self.panels.frames_for_widgets(cx.game_frame, cx.frame);
        self.panels.follow(cx.snap, cx.backend.library_version());
        self.panels.serve_assistant(cx.snap);
        self.panels.serve_avatar_gun(cx.snap);
        self.panels.menu_turn(cx.snap);
        self.panels.step_springs(dt);

        // Where everything is this turn.
        let Some(plane) = self.plane else {
            self.stuck.beat(false);
            return Turn::default();
        };
        // On the Quick Menu's hand a sheet rides with it, as the Quick Menu does. From the wheel it has nothing to ride.
        if self.panels.takeover.is_some() && self.takeover_plane.is_none() && menu == Some(Around::Wheel) {
            self.takeover_plane = Some(sheet_plane(&head, settings.vr_size * page));
        }
        // From the camera, beside it: a code is read through it, so it must stay in view.
        if self.panels.takeover.is_some() && self.takeover_plane.is_none() && menu == Some(Around::Camera) {
            let sheet = sheet_plane(&head, settings.vr_size * page);
            let left = -(301.0 * plane.unit + 360.0 * sheet.unit);
            let beside = Matrix34 { m: [[1.0, 0.0, 0.0, left], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
            self.takeover_plane = Some(Plane { frame: space::compose(&plane.frame, &beside), unit: sheet.unit });
        }
        if self.panels.takeover.is_none() || !matches!(menu, Some(Around::Wheel | Around::Camera)) {
            self.takeover_plane = None;
        }
        let sheet_up = self.panels.takeover.is_some();
        let camera_now = self.camera_plane_now;
        // Each part's rectangle in its plane this turn, once: the room's quad and the hand's are both made from it.
        let own_plane = self.takeover_plane.is_some();
        let lies: Vec<(Placed, f32)> = self.panels.all().map(|p| lies_now(p.placed, &p.appear, p.outward(), sheet_up, page, own_plane)).collect();
        let mut quads: Vec<(Quad, Placed)> = self
            .panels
            .all()
            .zip(&lies)
            .map(|(p, (lies, back))| {
                let sheet = matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
                // The camera's parts lie in the fitted panel's own plane, with no depth (camera-core); the page a code opened stood up on its top
                // edge; the cluster above a hand on that hand's plane (batch 1206).
                if let Some(camera) = camera_for(p.zone).filter(|_| Zone::CAMERA.contains(&p.zone)) {
                    return (camera_part_quad_rolled(&p.placed, &camera, camera_roll, hand_plane.as_ref(), &head, eye_positions), p.placed);
                }
                let on = if sheet { self.takeover_plane.unwrap_or(plane) } else { plane };
                let near = near(p.zone, sheet_up);
                let quad = if menu == Some(Around::Camera) && !sheet {
                    on.camera_quad_facing(&clear_of_sheet_at(p.placed, sheet_up, page), &head)
                } else {
                    // A sheet a press opened grows out of what was pressed, in its plane: only its overlay's place and width change, never its picture.
                    on.quad(lies, *back, near)
                };
                (quad, p.placed)
            })
            .collect();
        // Which part each of `quads` (and `placing`) is: the parts as they are now, before a press later in this turn can open a
        // sheet and add one (REL-2).
        let turn_zones: Vec<Zone> = self.panels.all().map(|p| p.zone).collect();

        let aligning = self.aligning.is_some();
        let from_wheel = self.takeover_plane.is_some();
        // How the parts on the hand follow it (Enzo: "both options"). The pose asked for lies ahead of now by what placing an overlay in the room takes to show, so that with no smoothing nothing
        // trails, and every move of the slider is then that much softer, with no jitter: what is told to SteamVR is where it lies, and it goes there at the next frame.
        // Nothing of the standalone menu rides a hand: it lies where it was placed.
        let hand_now = match open {
            _ if standalone => None,
            // (Before the eyes it rides the head, all else the same.)
            Open::Wheel(hand) => self.wheel_carrier(hand, &devices).map(|d| (hand, d)),
            Open::QuickMenu(hand) => devices[hand].map(|d| (hand, d)),
            Open::Closed => None,
        };
        let on_this_hand = hand_now.map(|(hand, _)| if menu == Some(Around::Wheel) { self.wheel_there(hand, menu_size) } else { (self.tune.quick_menu(hand), self.tune.qm_unit * settings.vr_size) });
        let springy = settings.vr_motion == VrMotion::Springy && !cx.snap.settings.reduce_motion;
        // D1 (batch 1227): the camera's tools are rigid on VRChat's panel while it is held or being measured, whatever Motion says: a
        // spring lags each tile by its own lever as the wrist turns, which the eye cannot tell from a calibration error. They spring again
        // once it lies.
        let camera_springy = springy && self.tools_drag.grabbed().is_none() && !(self.camera_reckon.held_hand().is_some() || self.camera_reposition.is_measuring() || self.camera_keeping);
        let seconds = now.duration_since(self.born).as_secs_f32();
        // With a page of ours over VRChat's menu the whole menu is ours, and goes with the hand as evenly as SteamVR can move it. The tiles alone lie beside VRChat's own
        // menu, which goes in VRChat's frames: they are seen in the same steps as it. Beside a page they go the way it goes, on the controller or in the room.
        let page_rides = settings.vr_pages_on_controller && sheet_up && !from_wheel && !aligning && matches!(open, Open::QuickMenu(_));
        let photons = self.photons(cx.steamvr);
        let leads = self.menu_way.turn(page_rides, cx.frame, cx.game_frame, photons, cx.prediction, now);
        let mut ahead = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, leads.law, &mut ahead);
        if let Some(by) = hand_now.and_then(|(_, device)| led_otherwise(cx.steamvr, &leads, device)) {
            self.smooth.iter_mut().for_each(|(_, s)| s.carry(&by));
            self.jelly.values_mut().for_each(|j| j.carry(&by));
        }
        let hand_carries = leads.hand.zip(hand_now).and_then(|(lead, (_, device))| device_ahead(cx.steamvr, lead, device));
        // The hand holding the menu, where it is shown from.
        let hand_shown = hand_now.map(|(hand, device)| {
            let pose = ahead[device as usize].device_to_absolute;
            let smooth = match &mut self.smooth {
                Some((was, smooth)) if *was == hand => smooth,
                held => &mut held.insert((hand, Smooth::at(&pose))).1,
            };
            let ms = if menu == Some(Around::Wheel) { settings.vr_smoothing_wheel_ms } else { settings.vr_smoothing_quick_menu_ms };
            (pose, smooth.step(&pose, ms.max(0.0) / 1000.0, dt))
        });
        let jelly = &mut self.jelly;
        let camera_jelly = &mut self.camera_jelly;
        let camera_flights = &mut self.camera_flights;
        let camera_aimed = self.camera_aimed;
        // Over VRChat's panel (not above a hand, where the parts are laid on the hand's plane): kept clear of it ([`above_the_panel`]).
        // Nor where the person dragged them aside of it: there they are where they were put.
        let aside = self.tools_drag.aside(drag_on);
        let over_panel = tools_on.hand().is_none() && !aside;
        let camera_unit = camera_now.map_or(super::camera_reckon::PANEL_WIDTH_M / camera_track::PANEL_SIZE[0], |c| c.unit);
        let mut placing: Vec<Placing> = self
            .panels
            .all()
            .zip(&quads)
            .zip(&lies)
            .map(|((p, (quad, _)), (lies, back))| {
                if camera_now.is_some() && Zone::CAMERA.contains(&p.zone) {
                    return camera_placing(p.zone, &p.placed, quad, camera_springy, camera_unit, camera_jelly, camera_flights, seconds, dt, camera_aimed, over_panel, picture_plane.as_ref().zip(eye_positions));
                }
                let sheet = matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
                // A sheet from the wheel stays in the room. What is being laid on VRChat's menu goes with the other hand.
                if aligning || (sheet && from_wheel) {
                    return Placing::Room;
                }
                let (Some((sharp, smooth)), Some((frame, unit))) = (hand_shown, on_this_hand) else { return Placing::Room };
                let near = near(p.zone, sheet_up);
                let on_hand = Plane { frame, unit }.quad(lies, *back, near).transform;
                // What lies in front of VRChat's menu keeps with it. What lies around it can dance (Enzo).
                if springy && !sheet {
                    let target = space::compose(&sharp, &on_hand);
                    let c = p.placed.rect.center();
                    let soft = (c.x.hypot(c.y) * unit / 0.25).min(1.0);
                    let state = jelly.entry(p.zone).or_insert_with(|| Jelly::at(&target));
                    return Placing::At(state.step(&target, soft, character(p.zone, seconds), dt));
                }
                Placing::At(space::compose(&smooth, &on_hand))
            })
            .collect();
        // What rides the hand rides it on as it closes with an effect.
        if crate::overlay::closing::Look::of(cx.snap).is_some() {
            if let (Some((_, device)), Some((_, smooth)), Some((frame, unit))) = (hand_now, self.smooth.as_ref(), on_this_hand) {
                let ms = if menu == Some(Around::Wheel) { settings.vr_smoothing_wheel_ms } else { settings.vr_smoothing_quick_menu_ms };
                self.riding.turn(device, *smooth, ms.max(0.0) / 1000.0, now);
                for ((p, place), (lies, back)) in self.panels.all().zip(&placing).zip(&lies) {
                    let sheet = matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
                    let Placing::At(at) = place else { continue };
                    if aligning || (sheet && from_wheel) || Zone::CAMERA.contains(&p.zone) {
                        continue;
                    }
                    let on_hand = Plane { frame, unit }.quad(lies, *back, near(p.zone, sheet_up)).transform;
                    let c = p.placed.rect.center();
                    let spring = self.jelly.get(&p.zone).filter(|_| springy && !sheet).map(|j| (*j, (c.x.hypot(c.y) * unit / 0.25).min(1.0)));
                    self.riding.part(p.zone, on_hand, spring, *at, now);
                }
            } else if let (Some((device, frame)), true) = (self.standalone.held().and_then(|hand| devices[hand]).zip(self.standalone.frame()), standalone && !aligning) {
                // The standalone menu, held: its parts lie on its frame, which goes with the hand.
                self.riding.turn_held(device, self.standalone, &frame, now);
                let back_to = space::inverse(&frame);
                for ((p, place), (quad, _)) in self.panels.all().zip(&placing).zip(&quads) {
                    if matches!(place, Placing::Room) && !Zone::CAMERA.contains(&p.zone) {
                        self.riding.part(p.zone, space::compose(&back_to, &quad.transform), None, quad.transform, now);
                    }
                }
            } else {
                // Those that are up lie in the room now; those that are not may be closing in this very turn.
                self.riding.off(self.panels.all().map(|p| p.zone));
            }
        }
        // A hand's own button disappears on arrival. It still finishes its clock
        // even when there was no destination panel to call camera_placing for it.
        self.camera_flights.retain(|_, flight| seconds - flight.start < FLIGHT_S);
        let trigger_samples = if cx.input_read && (camera_now.is_some() || self.camera_triggers.iter().any(|t| t.held())) {
            cx.actions.camera_trigger_samples(cx.steamvr)
        } else { [None; 2] };
        let trigger_edge = (0..2).any(|h| !self.trigger_was[h] && trigger_samples[h].is_some_and(|s| s.down));
        if trigger_edge {
            for ((q, placed), place) in quads.iter_mut().zip(&mut placing) {
                if !(placed.zone.in_camera_cluster() || placed.zone == Zone::CameraAct) || self.camera_flights.contains_key(&placed.zone) { continue; }
                let (mut frozen, mut pose) = (*q, *place);
                submitted_on_edge(&mut frozen, &mut pose, self.sent.0.get(&placed.zone));
                if let Placing::At(at) = pose {
                    if placed.zone == Zone::CameraAct || aside || picture_plane.as_ref().zip(eye_positions).is_none_or(|(pic, eyes)| PicturePath::new(pic, eyes, &frozen).beyond(&at)) {
                        (*q, *place) = (frozen, pose);
                    }
                }
            }
        }
        if hand_now.is_none() || !springy {
            self.jelly.clear();
        }
        if camera_now.is_none() || !camera_springy {
            self.camera_jelly.clear();
        }
        // The held camera's tools ride the holding controller (batch 1227 B): every part on VRChat's panel, not the cluster laid above a hand.
        let carrier = self.camera_carrier.filter(|_| camera_now.is_some());
        let on_hand_plane = hand_plane.is_some();
        // Dragged, they ride the hand that drags them: SteamVR moves them with it at every one of its frames.
        let dragged_by = self.tools_drag.grabbed().and_then(|(h, _)| devices[h]).map(|d| (d, poses[d as usize].device_to_absolute));
        let menu_on = self.standalone_carrier.filter(|_| standalone);
        // While something carries the person, what stands in their room is told where the game's frame has it, or on the headset.
        let with_them = on_room.carries();
        let stands = |zone: Zone| hand_now.is_none() || from_wheel && matches!(zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
        let (leaving, going_on) = (&self.leaving, self.going_on);
        self.sent.carry(&turn_zones, |zone| match dragged_by.filter(|_| Zone::CAMERA.contains(&zone) && !on_the_picture(zone) && (!on_hand_plane || on_the_hand(zone))) {
            Some(by) => Some(by),
            None if leaving.contains(&zone) => going_on,
            None if !Zone::CAMERA.contains(&zone) => menu_on.or(hand_carries).or(with_them.filter(|_| stands(zone))),
            None => carrier.filter(|_| Zone::CAMERA.contains(&zone) && !(on_hand_plane && on_the_hand(zone))),
        });
        if camera_now.is_none() { self.camera_flights.clear(); }
        if hand_now.is_none() {
            self.smooth = None;
        }

        // Who points at what.
        // A read that failed is not a hand gone: dropping the hover for it paints twice and shows it late; nor is one frame's pose read inactive.
        let hand_poses = devices.map(|d| d.map(|id| (id, poses[id as usize].device_to_absolute)));
        let laser_sampled = Instant::now();
        let laser_ages = self.pointers.step(cx.input_read.then(|| cx.actions.lasers(cx.steamvr, cx.prediction)), hand_poses, laser_sampled);
        let lasers = laser_ages.map(|l| l.map(|(m, _)| m));
        // Where each part is seen, smoothed or on its spring, and not where it is going: a pointer on what it sees is on it.
        // A button in flight takes no press: it is pressed where it lands ([`Flight`]).
        let where_seen: Vec<_> = quads.iter().zip(self.panels.all()).zip(&placing).map(|((q, p), place)| {
            let available = p.shown && has_overlay(&self.handles, p.zone) && !self.camera_flights.contains_key(&p.zone);
            let seen = if Zone::CAMERA.contains(&p.zone) {
                let seen = camera_input_quad(cx.overlay, q.0, place, self.sent.0.get_mut(&p.zone), available);
                if p.zone.in_camera_cluster() && self.camera_aimed.lifted == Some(p.zone) { unraised(seen, &q.0) } else { seen }
            } else { seen_at(q.0, place, available && self.sent.accepts_input(p.zone)) };
            (seen, q.1)
        }).collect();
        // A finger at a part stands in for that hand's laser, its touch for the trigger (`overlay::fingers`).
        let touches = self.fingers_turn(&cx, &where_seen, open, standalone, lasers);
        let lasers: [Option<Matrix34>; 2] = std::array::from_fn(|h| touches[h].map(|t| t.ray).or(lasers[h]));
        // VRChat's camera panel, while our tools stand around it: a laser by its X is VRChat's alone (`camera_reckon::by_the_close`).
        let camera_panel = picture_plane;
        let viewer = poses[0].pose_is_valid.then(|| space::position(&poses[0].device_to_absolute));
        let mut by_the_x = [false; 2];
        let sheet_unshown = self.sheet_unshown;
        let all_panels: Vec<&super::Panel> = self.panels.all().collect();
        let cluster_was = self.cluster_held;
        let trigger_was = self.trigger_was;
        let mut cluster_now: [Option<(Zone, super::Action)>; 2] = [None; 2];
        let mut hits: [Option<(usize, [f32; 2], space::Hit)>; 2] = std::array::from_fn(|i| {
            // Menu-hand exclusion applies to the menu it holds.
            let menu_hand = matches!(open, Open::Wheel(h) | Open::QuickMenu(h) if h == i);
            lasers[i].and_then(|tip| {
                let (o, d) = space::ray(&tip);
                // Choose between painted controls and other panels at their actual depths.
                let other = laser_on(&where_seen, o, d, |index, zone, uv| {
                    if zone.in_camera_cluster() || (menu_hand && !Zone::CAMERA.contains(&zone)) { return false; }
                    match zone {
                        // Text, countdown, framing guide and registration marks have no trigger action.
                        Zone::CameraCaption | Zone::CameraCount | Zone::CameraScan | Zone::CameraPattern | Zone::CameraGuide => false,
                        Zone::CameraAct => {
                            let p = all_panels[index];
                            super::panels::hit(&p.items,p.to_logical(uv)).is_some_and(|k| p.items[k].action != super::Action::Idle)
                        }
                        _ => true,
                    }
                });
                let cluster = camera_aim(&where_seen, &all_panels, o, d, cluster_was[i]);
                let hit = match cluster {
                    Some((hit, held)) if other.is_none_or(|(_, _, front)| hit.2.distance < front.distance - SAME_PLANE_M) => {
                        cluster_now[i] = Some(held);
                        hit
                    }
                    _ => {
                        let hit = other?;
                        let p = all_panels[hit.0];
                        if p.zone == Zone::CameraAct {
                            let k = super::panels::hit(&p.items, p.to_logical(hit.1))?;
                            cluster_now[i] = Some((p.zone,p.items[k].action));
                        }
                        hit
                    }
                };
                if !sheet_pressable(where_seen[hit.0].1.zone, sheet_unshown) {
                    return None;
                }
                // The cluster above this very hand is pointed at by the other (batch 1206).
                if hand_plane.is_some() && tools_on.hand() == Some(i) && on_the_hand(where_seen[hit.0].1.zone) {
                    return None;
                }
                // The line under VRChat's buttons is ours only where its button is: the line-up button is narrower than it (batch 1129 J).
                if where_seen[hit.0].1.zone == Zone::CameraAct && self.panels.all().nth(hit.0).is_some_and(|p| super::panels::hit(&p.items, p.to_logical(hit.1)).is_none()) {
                    return None;
                }
                if camera_panel.is_some_and(|c| Zone::CAMERA.contains(&where_seen[hit.0].1.zone) && super::camera_reckon::by_the_close(&c.frame, c.unit, viewer, o, d)) {
                    by_the_x[i] = true;
                    return None;
                }
                Some(hit)
            })
        });
        let geometric = cluster_now;
        let mut waiting_for_squeeze = [false; 2];
        let pulls = if cx.input_read && camera_now.is_some() { cx.actions.camera_trigger_pulls(cx.steamvr) } else { [None; 2] };
        for h in 0..2 {
            let chip = cluster_now[h].filter(|(z, _)| hits[h].is_some() && matches!(z, Zone::CameraTimer | Zone::CameraLength));
            let selectable = lasers[h].is_some_and(|tip| {
                let (o, d) = space::ray(&tip);
                !camera_panel.is_some_and(|c| super::camera_reckon::by_the_close(&c.frame, c.unit, viewer, o, d))
            }) && !(hand_plane.is_some() && tools_on.hand() == Some(h));
            if !selectable || (hits[h].is_some() && chip.is_none()) {
                self.camera_squeezes[h] = Default::default();
                continue;
            }
            let squeeze = &mut self.camera_squeezes[h];
            let captured = squeeze.step(laser_sampled, chip, pulls[h]);
            if let Some(held) = captured.or_else(|| squeeze.waiting(laser_sampled)).filter(|_| hits[h].is_none()) {
                let continuation = lasers[h].and_then(|tip| chip_squeeze::continuation(held, &where_seen, &all_panels, &tip));
                match continuation {
                    Some(hit) if captured.is_some() => {
                        hits[h] = Some(hit);
                        cluster_now[h] = Some(held);
                    }
                    Some(_) => waiting_for_squeeze[h] = true,
                    None => *squeeze = Default::default(),
                }
            }
        }
        for h in 0..2 {
            if hits[h].is_some_and(|(_, _, hit)| !super::super::actions::hit_in_view(cx.steamvr, &head, hit.point)) {
                hits[h] = None;
                self.camera_squeezes[h] = Default::default();
            }
        }
        // The keyboard under the page (batch 1253): the hands on it are none of the menus' pointers ([`keyboard`]).
        let on_keys = self.keyboard_turn(&cx, menu, standalone, sheet_up, page, &head, dt).then(|| {
            let hands = std::array::from_fn(|h| keyboard::Hand {
                ray: lasers[h].map(|tip| space::ray(&tip)),
                part: hits[h].map(|(_, _, hit)| hit.distance),
                busy: self.panel_press[h] || self.camera_triggers[h].held() || (self.active == Some(h) && trigger_was[h]),
            });
            let takes = self.keyboard.takes();
            self.keyboard.typed.aim(takes, hands, |point| super::super::actions::hit_in_view(cx.steamvr, &head, point))
        }).unwrap_or_default();
        for h in (0..2).filter(|&h| on_keys[h]) {
            (hits[h], cluster_now[h], waiting_for_squeeze[h]) = (None, None, false);
            self.camera_squeezes[h] = Default::default();
            self.trigger_owner[h] = None;
        }
        self.cluster_held = std::array::from_fn(|i| cluster_now[i].filter(|_| hits[i].is_some()));
        let active_block = cx.actions.blocked_active();
        let mut triggers = cx.actions.orbit_triggers(cx.steamvr, trigger_read_from(cx.input_read, active_block, self.block.blocked()));
        (0..2).for_each(|h| triggers[h] |= touches[h].is_some_and(|t| t.down));
        let on = hits.map(|h| h.is_some());
        let near_camera: [bool; 2] = std::array::from_fn(|h| {
            (hits[h].is_some_and(|(i, _, _)| Zone::CAMERA.contains(&where_seen[i].1.zone)) && !self.web_stand) || cluster_was[h].is_some() || waiting_for_squeeze[h]
        });
        // Read once, and only if the camera's routing runs this turn (as before: SteamVR's live setting only on a trigger's edge).
        let overrides_read = std::cell::OnceCell::new();
        let told_overrides = self.told.as_ref().is_some_and(|s| s.steamvr_overrides == Some(true));
        let overrides = || *overrides_read.get_or_init(|| if trigger_edge {
            cx.steamvr.setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY) == Some(true)
        } else {
            told_overrides
        });
        // (A finger's touch is no trigger's: what the trigger says ends nothing of it.)
        let untouched = |read: [Option<super::block::TriggerSample>; 2]| std::array::from_fn(|h| read[h].filter(|_| touches[h].is_none()));
        let samples = |ok: bool, actions: &Actions| if ok { untouched(actions.camera_trigger_samples(cx.steamvr)) } else { [None; 2] };
        let routed = route_pointer(
            PointerState { camera_triggers: &mut self.camera_triggers, block: &mut self.block, panel_press: &mut self.panel_press, active: self.active, trigger_was: self.trigger_was },
            on, on_keys, near_camera, &mut triggers,
            |h| {
                let fresh = overrides() && laser_ages[h].is_some_and(|(_, age)| age.is_zero() || age + laser_sampled.elapsed() <= LASER_HOLD);
                (on[h] && fresh, waiting_for_squeeze[h] && fresh)
            },
            active_block, untouched(trigger_samples),
            |wanted| {
                cx.actions.set_block(wanted);
                let ok = cx.input_read && cx.actions.update(cx.steamvr);
                samples(ok, cx.actions)
            },
        );
        let (blocked, press_allowed, was) = (routed.blocked, routed.press_allowed, routed.was);
        // The wheel's own hand chooses with its trigger: whatever else is in front gets none of it.
        cx.actions.set_block(std::array::from_fn(|h| blocked[h] || self.before.wheel.is_some_and(|(hand, _)| hand == h)));
        for h in 0..2 {
            // Keep a drag with the surface where it began, even if its laser leaves.
            if !blocked[h] {
                self.trigger_owner[h] = None;
            } else if !triggers[h] || !was[h] {
                self.trigger_owner[h] = hits[h].map(|(i, _, _)| where_seen[i].1.zone).or(self.trigger_owner[h]);
            }
        }
        // Each trigger edge near the camera's tools, with what the laser was then: where a press went and why (batch 1207).
        for hand in 0..2 {
            if triggers[hand] == trigger_was[hand] || (camera_panel.is_none() && hits[hand].is_none() && cluster_was[hand].is_none()) {
                continue;
            }
            let ray = lasers[hand].map(|tip| space::ray(&tip));
            let on = hits[hand].and_then(|(panel, _, _)| where_seen.get(panel)).map(|(_, p)| p.zone);
            super::super::vr_log::line(&format!(
                "laser edge: {} {}, laser {}, ray {:?}, shown before {:?}, now {:?} on {:?}, geometric {:?}, pull {:?}, override active at initial sample {}, tool captured {}", // i18n: not shown (a log's line)
                if hand == 0 { "left" } else { "right" },
                if triggers[hand] { "down" } else { "up" },
                laser_ages[hand].map_or("none".to_owned(), |(_, age)| format!("{} ms old", age.as_millis())), // i18n: not shown (a log's line)
                ray.map(|(o, d)| (o.map(|v| (v * 1000.0).round() / 1000.0), d.map(|v| (v * 1000.0).round() / 1000.0))),
                cluster_was[hand],
                cluster_now[hand],
                on,
                geometric[hand], pulls[hand], active_block[hand], self.camera_triggers[hand].captured(),
            )); // i18n: not shown (a log's line)
        }
        for hand in 0..2 {
            if by_the_x[hand] && triggers[hand] != self.trigger_was[hand] && triggers[hand] && !active_block[hand] && !self.camera_triggers[hand].captured() {
                super::super::vr_log::line(&format!("laser: {} pressed by VRChat's camera X, left to VRChat (our camera tools took nothing)", if hand == 0 { "left" } else { "right" })); // i18n: not shown (a log's line)
            }
        }
        // What each hand's stick does where its laser is: moves in the 3D capture lying in the page's hole, or flips the captures on its side panel (K-small-stick, K-carousel).
        let stick_spots: [Option<super::super::worlds::panel::StickSpot>; 2] = std::array::from_fn(|i| hits[i].and_then(|(panel, uv, _)| self.panels.stick_spot(panel, uv)));
        // The standalone menu taken by a grip (batch 1202 round 4): that hand's grip is taken from VRChat while its laser is on the menu and while it
        // holds it, by the trigger's rules (one held when the laser came stays VRChat's; one begun on it stays ours until let go); a grip pulled on it
        // with the grip already taken takes it.
        let grips = if cx.input_read { cx.actions.orbit_grips(cx.steamvr, self.grip_block.blocked()) } else { self.grip_was };
        let grip_taken_before = self.grip_block.blocked();
        // The camera's "Grab to drag" takes the grip by the same rules.
        let on_drag: [bool; 2] = std::array::from_fn(|i| self.cluster_held[i].is_some_and(|(_, action)| action == super::Action::CameraDrag) || self.tools_drag.grabbed() == Some((i, true)));
        // A hand at one of the menu's ends takes it there, wherever its laser goes ([`ends`]).
        let ends_at = self.standalone.frame().filter(|_| standalone).and_then(|frame| {
            let parts = quads.iter().zip(self.panels.all()).filter(|(_, p)| p.shown && !Zone::CAMERA.contains(&p.zone)).map(|((quad, _), _)| *quad);
            let lies = ends::lies(&frame, parts)?;
            let hands = std::array::from_fn(|i| devices[i].map(|d| space::position(&poses[d as usize].device_to_absolute)));
            Some((lies, ends::near(hands, &lies)))
        });
        let at_end = ends_at.map_or([false; 2], |(_, (_, takes))| takes);
        let grip_hands: [HandNow; 2] = std::array::from_fn(|i| HandNow { on_panel: on_drag[i] || standalone && (at_end[i] || hits[i].is_some() || self.standalone.held() == Some(i)), trigger: grips[i] });
        let grip_taken = self.grip_block.step(grip_hands, standalone || camera_now.is_some());
        cx.actions.set_grip_block(grip_taken);
        self.tools_grip = std::array::from_fn(|i| grip_taken[i] && on_drag[i]);
        let tools_at = hand_plane.or(tools_plane).map(|p| p.frame);
        if let Some((h, by_grip)) = self.tools_drag.grabbed() {
            if !(if by_grip { grips[h] } else { triggers[h] }) {
                self.let_go_of_the_tools();
            }
        } else if let Some(h) = (0..2).find(|&i| grips[i] && !self.grip_was[i] && grip_taken_before[i] && on_drag[i]) {
            if let (Some(pose), Some(tools)) = (hands_at[h], tools_at) {
                self.tools_drag.begin(drag_on, h, true, &pose, &tools);
            }
        }
        if standalone {
            let took: [bool; 2] = std::array::from_fn(|i| grips[i] && !self.grip_was[i] && grip_taken_before[i] && (at_end[i] || hits[i].is_some()) && !touches[i].is_some_and(|t| t.down));
            let held_hands: [Option<Matrix34>; 2] = std::array::from_fn(|i| devices[i].map(|d| poses[d as usize].device_to_absolute));
            if let Some(grabbed) = self.standalone.grip(took, grips, held_hands, &head) {
                super::super::vr_log::line(&format!("standalone menu: {grabbed:?}")); // i18n: not shown (a log's line)
            }
        }
        self.grip_was = grips;
        self.stuck.beat(blocked != [false; 2] || grip_taken != [false; 2]);
        if hits.iter().any(Option::is_some) || on_keys != [false; 2] {
            self.pointing_since = now;
        }
        let quick_menu = matches!(self.buttons.open(), Open::QuickMenu(_));
        // (Our own menus are there because they are: nothing of them has to be guessed.)
        let idle = if own.is_some() { Duration::ZERO } else { now.duration_since(self.pointing_since) };
        match idle_step(idle, quick_menu, self.idle_looked.map(|t| now.duration_since(t))) {
            IdleStep::Stay => {}
            IdleStep::Look => {
                self.idle_looked = Some(now);
                self.qm_check.idle(now);
            }
            IdleStep::LetGo if quick_menu => {
                self.buttons.reset_because("no press, no laser on our parts and VRChat's Quick Menu not seen for IDLE_UNSEEN (300 s)"); // i18n: not shown (a menu mismatch report's line)
            }
            IdleStep::LetGo => {
                self.buttons.reset_because("no press, no laser on our parts and nothing seen of VRChat's menu for IDLE_OPEN (60 s)"); // i18n: not shown (a menu mismatch report's line)
            }
        }
        // The pointer ([`route_pointer`]): the hand that pressed stays; else the right, else the left.
        let let_go = routed.let_go;
        if let_go.is_some() {
            self.panels.release();
        }
        self.active = routed.active;
        let pointer = self.active.and_then(|h| hits[h]).map(|(panel, uv, _)| {
            let logical: Pos2 = self.panels.all().nth(panel).map_or(Pos2::ZERO, |p| p.to_logical(uv));
            (panel, logical)
        });
        self.panels.hover(pointer);
        for h in (0..2).filter(|&h| touches[h].is_some_and(|t| t.down) && !std::mem::replace(&mut self.touched[h], true)) {
            let felt = on_keys[h] || self.active == Some(h) && hits[h].is_some() && self.panels.on_something();
            if felt {
                cx.actions.pulse(cx.steamvr, h);
            }
            super::super::vr_log::line(&format!("finger: {} touches {:?}, {}", if h == 0 { "left" } else { "right" }, touches[h].map(|t| t.key), if felt { "pressed" } else { "nothing there" })); // i18n: not shown (a log's line)
        }
        (0..2).filter(|&h| !touches[h].is_some_and(|t| t.down)).for_each(|h| self.touched[h] = false);
        // A laser on the cluster holds its springs; the round button pointed at lifts (the next frame's places, batch 1207).
        let on_cluster = |h: &Option<(usize, [f32; 2], space::Hit)>| h.and_then(|(i, _, _)| where_seen.get(i)).map(|(_, p)| p.zone).filter(|z| z.in_camera_cluster());
        let lifted = self.active.and_then(|h| on_cluster(&hits[h])).filter(|z| !matches!(z, Zone::CameraTimer | Zone::CameraLength));
        self.camera_aimed.step(hits.iter().any(|h| on_cluster(h).is_some()), lifted, dt);
        // Where a laser is on the camera's parts, and what a press there hit: a headset's session says what a press did.
        if let Some((zone, at)) = pointer.and_then(|(panel, at)| self.panels.all().nth(panel).map(|p| (p.zone, at))).filter(|(zone, _)| Zone::CAMERA.contains(zone)) {
            let pressing = self.active.is_some_and(|h| triggers[h] != self.trigger_was[h]);
            if pressing || self.laser_said.due(Duration::from_millis(500)) {
                super::super::vr_log::line(&format!("laser: {} on {zone:?} at ({:.0}, {:.0}){}", if self.active == Some(0) { "left" } else { "right" }, at.x, at.y, if pressing { ", trigger changed" } else { "" })); // i18n: not shown (a log's line)
            }
        }
        let mut turn = Turn::default();
        turn.stick_spots = stick_spots;
        // What Home says it was pressed on, once it drew the press.
        turn.clicked |= self.panels.take_launcher_press();
        // The VR sandbox's press inlet (`SANDBOX_PRESS_PORT`): a part named by a datagram is pressed as a laser would.
        if let Some(name) = sandbox_press_asked() {
            turn.clicked |= self.sandbox_press(&name, cx.snap);
        }
        // A stick taken on the carousel flips its captures, side to side (its up and down does nothing there).
        if cx.input_read {
            let taken = cx.actions.sticks_taken();
            let flipping = (0..2).find(|&h| taken[h] && stick_spots[h] == Some(super::super::worlds::panel::StickSpot::Flip));
            let x = flipping.and_then(|h| cx.pads.get_or_insert_with(|| cx.actions.sticks(cx.steamvr)).map(|pads| pads.sticks[h].x)).unwrap_or(0.0);
            turn.clicked |= self.panels.flip_stick(x);
        }
        // Lining up: the corners follow the laser that took them while its trigger is held (its press stays ours until let go). Edge-on to
        // the panel, or far past it, the laser drags nothing (the drag pauses), and the tools never go farther than
        // [`camera_reckon::LINE_UP_REACH_M`] from where lining up found them: Done and Reset stay in reach (Astra, camera-layout-8 1).
        if let (Some((hand, grabbed, fixed)), Some(panel)) = (self.camera_drag, camera_panel.filter(|_| self.camera_lining)) {
            match lasers[hand].filter(|_| triggers[hand]) {
                Some(tip) => {
                    let (o, d) = space::ray(&tip);
                    if let Some(now) = super::camera_reckon::line_up_drag_spot(&panel.frame, panel.unit, o, d) {
                        match fixed {
                            Some(fixed) => self.camera_reckon.resize_to(fixed, grabbed, now),
                            None => self.camera_reckon.drag_to(grabbed, now),
                        }
                        if let Some((entry, _)) = self.before_line_up {
                            let (shift, width) = self.camera_reckon.adjustment();
                            let kept = super::camera_reckon::line_up_within_reach(entry, shift);
                            if kept != shift {
                                self.camera_reckon.restore_adjustment((kept, width));
                            }
                        }
                    }
                }
                None => self.camera_drag = None,
            }
        }
        if let Some(h) = self.active {
            let (down, was) = (triggers[h], was[h]);
            let on_line_up = hits[h].is_some_and(|(panel, _, _)| where_seen.get(panel).is_some_and(|(_, p)| p.zone == Zone::CameraLineUp));
            // Only a press that began blocked is the panels'.
            if down && !was && press_allowed[h] && on_line_up && self.camera_lining {
                // On the corners while lining up: a drag, of all of them or, near one, of that corner (the opposite one stays).
                let spot = camera_panel.zip(lasers[h]).and_then(|(panel, tip)| {
                    let (o, d) = space::ray(&tip);
                    super::camera_reckon::line_up_drag_spot(&panel.frame, panel.unit, o, d)
                });
                if let Some(spot) = spot {
                    self.camera_drag = Some((h, spot, line_up_corner(spot)));
                    turn.clicked = true;
                }
            } else if down && !was && press_allowed[h] {
                let zone = hits[h].and_then(|(panel, _, _)| where_seen.get(panel).map(|(_, p)| p.zone));
                let action = hits[h].and_then(|(panel, uv, _)| self.panels.all().nth(panel).and_then(|p| super::panels::hit(&p.items, p.to_logical(uv)).map(|i| p.items[i].action)));
                let pressed = self.panels.press(cx.snap);
                turn.clicked |= pressed.clicked;
                note_press(&mut self.panel_press, h, zone);
                if action == Some(super::Action::CameraDrag) && pressed.clicked && self.tools_drag.grabbed().is_none() {
                    if let (Some(pose), Some(tools)) = (hands_at[h], tools_at) {
                        self.tools_drag.begin(drag_on, h, false, &pose, &tools);
                    }
                }
                if let Some(zone) = zone.filter(|zone| Zone::CAMERA.contains(zone)) {
                    super::super::vr_log::line(&format!("camera tools: press {zone:?} {action:?} by the {} hand, {} (ms {})", if h == 0 { "left" } else { "right" }, if pressed.clicked { "taken" } else { "nothing under it" }, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()))); // i18n: not shown (a log's line)
                }
            } else if !down && was && let_go.is_none() {
                self.panels.release();
            }
        }
        turn.clicked |= self.keyboard.typed.triggers(&mut self.panels, cx.snap, std::array::from_fn(|h| triggers[h] && on_keys[h]), was, press_allowed, now);
        self.trigger_was = triggers;
        // Backspace held on a page's keyboard, after the let-gos: nothing more goes once the trigger is up.
        turn.clicked |= self.panels.hold_backspace(cx.snap);

        // Beams, from the tip to where they end.
        for hand in 0..2 {
            let keys = self.keyboard.typed.hit(hand).zip(self.keyboard.typed.at()).map(|(hit, at)| (hit.point, at.transform));
            let ends = keys.or(hits[hand].map(|(panel, _, hit)| (hit.point, where_seen[panel].0.transform)));
            let beam = ends.zip(lasers[hand]).zip(devices[hand]).map(|(((end, surface), tip), device)| laser::Laser {
                device,
                grip: poses[device as usize].device_to_absolute,
                tip,
                eyes: space::position(&head),
                end,
                surface,
                pressed: triggers[hand],
                finger: touches[hand].map(|t| t.gap),
            });
            self.lasers.update(cx.overlay, cx.presenter, hand, beam);
        }

        turn.worlds = self.panels.world_relay(cx.world_status.clone());
        for asked in &turn.worlds {
            match asked {
                super::super::worlds::Relayed::Show(_) | super::super::worlds::Relayed::ShowLocal { .. } => self.showed_view = true,
                super::super::worlds::Relayed::View(super::super::worlds::panel::Action::Hide) => self.showed_view = false,
                super::super::worlds::Relayed::View(_) => {}
                super::super::worlds::Relayed::Prepare(_) => {}
            }
        }
        // VRChat's own menu, as far as it reaches round its plane, and each part of ours that shows. What is in a sheet's hole is told apart where it is used.
        turn.menus_up = quads.iter().zip(self.panels.all()).filter(|(_, p)| p.shown).map(|((q, _), _)| super::super::worlds::stereo::MenuBox { place: q.transform, width: q.width, height: q.height }).collect();
        if let Some(at) = self.keyboard.typed.at().filter(|_| self.keyboard.visible()) {
            turn.menus_up.push(super::super::worlds::stereo::MenuBox { place: at.transform, width: at.width, height: at.height });
        }
        if let Some(plane) = self.plane.as_ref() {
            let (width, height) = match menu {
                Some(Around::Wheel) => (218.0, 218.0),
                Some(Around::Camera) => (super::camera_track::PANEL_SIZE[0], super::camera_track::PANEL_SIZE[1]),
                _ => (704.0, 524.0),
            };
            turn.menus_up.push(super::super::worlds::stereo::MenuBox { place: plane.frame, width: width * plane.unit, height: height * plane.unit });
        }
        if let Some(camera) = self.camera_plane_now.filter(|_| camera_too) {
            turn.menus_up.push(super::super::worlds::stereo::MenuBox { place: camera.frame, width: camera_track::PANEL_SIZE[0] * camera.unit, height: camera_track::PANEL_SIZE[1] * camera.unit });
        }
        turn.camera_only = menu == Some(Around::Camera) && self.panels.all().all(|p| !p.shown || Zone::CAMERA.contains(&p.zone));
        turn.small_place = self.panels.small_place_on_sheet().and_then(|hole| small_place_in(&turn_zones, &quads, &placing, hole));
        // Our layer between the capture and VRChat's menu (G1): drawn behind the capture in its own pictures, through the hole and under the sheet round it.
        turn.small_opening = turn.small_place.zip(self.panels.small_place_on_sheet()).and_then(|((at, radius), hole)| {
            use super::super::worlds::opening::{self, Look, Opening};
            let page = turn_zones.iter().position(|z| *z == Zone::Takeover)?;
            let (_, page_quad) = placed_at(&quads, &placing, page)?;
            let half = [hole.width() / 1024.0 * page_quad.width / 2.0, hole.height() / 576.0 * page_quad.height / 2.0];
            let sheet = turn_zones.iter().position(|z| *z == Zone::SheetBack).unwrap_or(page);
            let (sheet_frame, sheet_quad) = placed_at(&quads, &placing, sheet)?;
            let sheet = opening::rect_from(&at, &sheet_frame, sheet_quad.width, sheet_quad.height);
            let accent = super::panels::look::accent();
            Some(Opening::in_sheet(at, half, sheet, radius, Look::ours([accent.r(), accent.g(), accent.b()], super::panels::look::retro())))
        });
        // The stick's up and down scrolls what is on the sheet, unless a hand holds what shows small: that is zoomed with it. The stick that does not walk, as VRChat's turning one.
        // Nor a stick taken to move in the capture or to flip captures: that is what it does then.
        if (self.panels.sheet_open() || self.panels.web_pointed()) && !cx.world_status.small_held && cx.input_read && !(cx.actions.sticks_taken()[scroll] && turn.stick_spots[scroll].is_some()) {
            if let Some(pads) = *cx.pads.get_or_insert_with(|| cx.actions.sticks(cx.steamvr)) {
                self.panels.stick(pads.sticks[scroll].y, dt, cx.snap);
            }
        }
        turn.menu_hand = match open {
            Open::Wheel(hand) | Open::QuickMenu(hand) => Some(hand),
            Open::Closed => None,
        };
        if self.hole_logged.due(Duration::from_secs(1)) && cx.world_status.small {
            super::super::vr_log::line(&format!("panel: {} small place {:?} world panel status small {} docked {} shown {} stage {:?}", self.panels.hole_report(), turn.small_place.map(|(at, r)| ([at.m[0][3], at.m[1][3], at.m[2][3]], r)), cx.world_status.small, cx.world_status.small_docked, cx.world_status.shown, cx.world_status.stage)); // i18n: not shown (a log's line)
        }
        // The standalone menu's page closed closes it (its close, Back from All tools), in the turn it is pressed.
        // A code's page on its own stand goes with that stand ([`Self::web_stands`]).
        if standalone && !self.web_stand && !self.panels.sheet_open() {
            self.standalone.close();
            super::super::vr_log::line("standalone menu: its page closed, it closes"); // i18n: not shown (a log's line)
            let after = menu_to_show(open, false, &settings, camera_plane.is_some() && self.camera_said_off.is_none());
            leaves_with_its_page(&mut self.panels, after, cx.snap);
        }
        if own_quick_menu && !self.panels.sheet_open() {
            self.buttons.reset_because("our own Quick Menu's page closed"); // i18n: not shown (a menu mismatch report's line)
        }
        // Pictures, then each overlay where it goes.
        turn.sheet_presented = self.show(&mut cx, &quads, &placing);
        match ends_at.filter(|_| self.standalone.is_open()) {
            Some((lies, (shows, _))) => {
                let on = self.standalone_carrier.map_or(on_room, |(device, pose)| room::On::Device(device, pose));
                let both = self.standalone.in_both();
                self.ends.turn(cx.overlay, cx.presenter, &self.key, &lies, if both { [1.0; 2] } else { shows }, both, super::panels::look::accent(), on, now, dt);
            }
            None => self.ends.destroy(cx.overlay, Some(cx.presenter)),
        }
        if self.keyboard.show(cx.overlay, cx.presenter, &mut self.panels.shell_ctx, &self.key, cx.snap, on_room, now, dt) {
            // Every slot of SteamVR's is taken: the parts that are away give theirs, and it asks again.
            self.give_back_hidden(cx.overlay, cx.presenter);
        }
        for h in 0..2 {
            if let Some(zone) = self.trigger_owner[h].filter(|&z| !self.sent.accepts_input(z) || !sheet_pressable(z, self.sheet_unshown)) {
                super::super::vr_log::line(&format!("trigger release: hand {h}, {zone:?} hidden or not submitted")); // i18n: not shown (diagnostics)
                self.trigger_owner[h] = None;
                self.block.set(h, false);
                self.camera_triggers[h].leave();
                self.panel_press[h] = false;
                cx.actions.set_block(self.block.blocked());
            }
        }
        #[cfg(windows)]
        self.panels.video_visibility(cx.snap, true, self.sent.0.get(&Zone::CameraVideo).is_some_and(|p| p.shown.0 == Some(true) && p.alpha.0.is_some_and(|a| a > 0.)));
        self.camera_parts_seen.clear();
        if camera_now.is_some() {
            for (base, placed) in &quads {
                if on_the_hand(placed.zone) {
                    let actual = presented_camera_quad(*base, self.sent.0.get(&placed.zone), true);
                    if actual.width > 0. { self.camera_parts_seen.insert(placed.zone, actual.transform); }
                }
            }
        }
        // The flight recorder: each button's middle and size where it is seen, once a second while the tools show and when a change of
        // place has landed, so a press that missed in a headset can be laid against where the button was (and the sandbox aims from it).
        let landed = self.camera_flying_said && self.camera_flights.is_empty();
        self.camera_flying_said = !self.camera_flights.is_empty();
        // In a build the VR sandbox started, the same every frame to its press script (`PARTS_FEED_PORT`): it aims where each part is seen.
        let feed = parts_feed();
        let said = camera_now.is_some() && !self.camera_parts_seen.is_empty() && (landed || self.camera_parts_said.due(parts_line_every()));
        if let Some(camera) = camera_now.filter(|_| !self.camera_parts_seen.is_empty() && (said || feed.is_some())) {
            let mut parts = Vec::new();
            for (base, placed) in &quads {
                let Some(p) = self.panels.all().find(|p| p.zone == placed.zone && Zone::CAMERA.contains(&p.zone)) else { continue };
                let quad = presented_camera_quad(*base, self.sent.0.get(&placed.zone), p.shown);
                if quad.width <= 0. { continue; }
                let pose = quad.transform;
                for item in &p.items {
                    let r = item.rect;
                    // Where it is drawn (`camera_cluster::target`, what the generous hit measures from); what is not pressable, its rect.
                    let (c, radius) = super::panels::camera_cluster::target(item).unwrap_or((r.center(), r.width().min(r.height()) / 2.0));
                    let (cx, cy) = (c.x, c.y);
                    let (u, v) = (cx / p.logical.x.max(1.0), cy / p.logical.y.max(1.0));
                    let at = space::apply(&pose, [(u - 0.5) * quad.width, (0.5 - v) * quad.height, 0.0]);
                    parts.push(format!("{{\"zone\":\"{:?}\",\"action\":\"{:?}\",\"at\":[{:.4},{:.4},{:.4}],\"r\":{:.4}}}", p.zone, item.action, at[0], at[1], at[2], radius / p.logical.x.max(1.0) * quad.width));
                }
            }
            let m = camera.frame.m;
            let camera = (0..3).flat_map(|i| (0..4).map(move |j| format!("{:.4}", m[i][j]))).collect::<Vec<_>>().join(",");
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let held = self.camera_reckon.held_hand().map_or("null".to_owned(), |h| h.to_string());
            let body = format!("\"on\":\"{tools_on:?}\",\"held\":{held},\"landed\":{landed},\"camera\":[{camera}],\"parts\":[{}]", parts.join(","));
            if said {
                super::super::vr_log::line(&format!("camera tools: parts {{\"ms\":{ms},{body}}}")); // i18n: not shown (a log's line)
            }
            if let Some(socket) = feed {
                let aimed = self.camera_aimed;
                let lifted = aimed.lifted.map_or("null".to_owned(), |z| format!("\"{z:?}\""));
                // Report the item actually hovered by the active pointer, including Line up.
                let lit = self.panels.all().find_map(|p| {
                    let i = p.hover?;
                    let item = p.items.get(i)?;
                    (Zone::CAMERA.contains(&p.zone) && item.action != super::Action::Idle &&
                        self.sent.0.get(&p.zone).is_some_and(|s| s.shown.0 == Some(true)))
                        .then_some((p.zone, item.action))
                });
                let pointed: [String; 2] = std::array::from_fn(|h| lit.filter(|_| self.active == Some(h))
                    .map_or("null".to_owned(), |(zone,action)| format!("\"{zone:?}|{action:?}\"")));
                // The Quick Menu's tiles and a sheet's items where they are seen, so the sandbox's script reaches a sheet's slider with the
                // camera up (camera-layout-9: a slider held across the camera's parts). Each item's middle, half its width and the panel's across.
                let others: Vec<String> = quads.iter().filter(|(_, placed)| Zone::QUICK_MENU.contains(&placed.zone) || placed.zone == Zone::Takeover).filter_map(|(base, placed)| {
                    let p = self.panels.all().find(|p| p.zone == placed.zone)?;
                    // A sheet's page has no overlay of its own (it is drawn on its back's, `has_overlay`): where it was placed this turn.
                    let told = presented_camera_quad(*base, self.sent.0.get(&placed.zone), p.shown);
                    let quad = if told.width > 0. { told } else if p.shown { *base } else { told };
                    let across = space::unit(space::axis(&quad.transform, 0))?;
                    (quad.width > 0.).then(|| p.items.iter().filter(|item| item.action != super::Action::Idle).map(|item| {
                        let c = item.rect.center();
                        let (u, v) = (c.x / p.logical.x.max(1.0), c.y / p.logical.y.max(1.0));
                        let at = space::apply(&quad.transform, [(u - 0.5) * quad.width, (0.5 - v) * quad.height, 0.0]);
                        let half = item.rect.width() / 2.0 / p.logical.x.max(1.0) * quad.width;
                        let r = item.rect.width().min(item.rect.height()) / 2.0 / p.logical.x.max(1.0) * quad.width;
                        format!("{{\"zone\":\"{:?}\",\"action\":\"{:?}\",\"at\":[{:.4},{:.4},{:.4}],\"r\":{r:.4},\"half\":{half:.4},\"across\":[{:.4},{:.4},{:.4}]}}", p.zone, item.action, at[0], at[1], at[2], across[0], across[1], across[2])
                    }).collect::<Vec<_>>())
                }).flatten().collect();
                let datagram = format!("{{\"qpc_ns\":{},\"ms\":{ms},\"firm\":{:.3},\"lifted\":{lifted},\"flying\":{},\"pointed\":[{},{}],\"others\":[{}],{body}}}", orbiters_core::clock::now_ns(), aimed.firm, !self.camera_flights.is_empty(), pointed[0], pointed[1], others.join(","));
                let _ = socket.send_to(datagram.as_bytes(), (std::net::Ipv4Addr::LOCALHOST, PARTS_FEED_PORT));
            }
        }

        self.last_shown = true;
        let facts = &self.panels.facts;
        let small = if cx.world_status.small_taken { "small-taken" } else if cx.world_status.small_docked { "small-in-its-hole" } else if cx.world_status.small { "small" } else { "" };
        self.moments.see(cx.steamvr, format!("{menu:?} {:?} {:?} {small}", facts.sheet, facts.pointed)); // i18n: not shown (a file's name)
        turn
    }

    /// Whether VRChat's Quick Menu is where the buttons say (I-qm-leave, Enzo 2026-11-13): after a click VRChat got while it is taken as open (one of its own buttons
    /// may have opened its Main Menu in its place), and after the menu button, its row of tabs is looked for in the eye's picture where Orbiters' plane is seen.
    fn quick_menu_looks(&mut self, cx: &Cx<'_, '_>, now: Instant) {
        use super::qm_buttons::{Ask, Look, Sight, Verdict};
        let open = self.buttons.open();
        if open != self.qm_taken {
            // What VRChat's menu is taken as, and why, at each change: everything of ours follows it (batch 1213: our parts went away with the
            // wheel still up after a press on them, and nothing said why).
            super::super::vr_log::line(&format!("menu buttons: {:?} -> {open:?}: {}", self.qm_taken, self.buttons.why())); // i18n: not shown (a log's line)
            self.qm_clicks.reset();
            self.buttons.check_after_change(&mut self.qm_check, now);
            if matches!(open, Open::Wheel(_)) {
                self.wheel_check.start(now);
                self.pointing_since = now;
            }
            self.qm_taken = open;
        } else if self.buttons.releases() != self.qm_releases {
            // A press that changed nothing here (round 2: both buttons together left ours closed while VRChat opened its Quick Menu): look as well.
            match open {
                Open::QuickMenu(_) => self.qm_check.taken(true, now),
                _ => self.qm_check.pressed(now),
            }
        }
        self.qm_releases = self.buttons.releases();
        let menu_hand = match open {
            Open::QuickMenu(hand) => Some(hand),
            Open::Closed | Open::Wheel(_) => self.buttons.last_hand(),
        };
        if let Some(hand) = menu_hand.filter(|_| cx.input_read) {
            let triggers = cx.actions.orbit_triggers(cx.steamvr, self.block.blocked());
            let pointing = std::array::from_fn(|i| i != hand);
            if matches!(open, Open::QuickMenu(_)) && self.qm_clicks.step(self.block.blocked(), triggers, pointing) {
                super::super::vr_log::line("quick menu: VRChat got a click: looking whether its Quick Menu is still there"); // i18n: not shown (a log's line)
                self.qm_check.clicked(now);
                self.buttons.vrchat_got_a_click(now);
                // Someone is at VRChat's menu: not a menu forgotten (IDLE_OPEN).
                self.pointing_since = now;
            }
            // Where it landed, whatever is taken as open: on the Quick Menu's panel, it may be its Respawn.
            self.ghost.triggers(triggers, |h| (h != hand).then(|| vrchat_laser_on_menu(cx, hand)).flatten());
            if self.menu_clicks.step(self.block.blocked(), triggers, pointing) {
                if click_on_quick_menu(cx, hand, &self.tune) {
                    super::super::vr_log::line(&format!("quick menu: VRChat got a click on its Quick Menu's panel (hand {hand}), taken as {open:?}")); // i18n: not shown (a log's line)
                    self.buttons.quick_menu_activated(now, hand);
                }
                if let Some(press) = self.ghost.pressed(1 - hand, vrchat_laser_on_menu(cx, hand)).filter(|_| matches!(open, Open::QuickMenu(_))) {
                    let [x, y] = press.at;
                    let decides = self.ghost.decides(1 - hand, press, now);
                    super::super::vr_log::line(&format!("quick menu: VRChat's laser pressed {} at {x:.0}, {y:.0} (hand {hand}), its Main Menu {:.0} %, decides {decides}", press.tile.unwrap_or("no tile"), press.main_menu * 100.0)); // i18n: not shown (a log's line)
                    crate::mismatch::note("decide: VRChat's laser pressed", || format!("{} at {x:.0}, {y:.0}, its Main Menu {:.0} %", press.tile.unwrap_or("no tile"), press.main_menu * 100.0)); // i18n: not shown (a menu mismatch report's line)
                    if decides {
                        self.buttons.main_menu_pressed();
                    }
                }
            }
        }
        let look = self.qm_sight.as_mut().and_then(|s| s.take());
        if let (Open::Wheel(hand), Some(Look::Wheel(at, found))) = (open, &look) {
            let visible = self.wheel_check.visible(now);
            if self.buttons.wheel_looked(&mut self.wheel_check, hand, now, *at, *found) {
                if self.buttons.open() == Open::Closed {
                    self.camera_search.begin(now);
                }
                return;
            }
            if self.wheel_check.visible(now) {
                self.pointing_since = now;
            }
            if !visible && self.wheel_check.visible(now) {
                super::super::vr_log::line("menu buttons: wheel confirmed in the eye"); // i18n: not shown (diagnostics)
            }
        }
        let tabs = match look { Some(Look::Tabs(n)) => Some(n), _ => None };
        if let Some(found) = tabs.filter(|&found| self.qm_check.accept(now, found)) {
            if matches!(open, Open::QuickMenu(_)) && found.is_some_and(|n| n >= super::qm_buttons::SEEN_AT_LEAST) {
                // Seen there: what is taken as open is so (IDLE_OPEN).
                self.pointing_since = now;
            }
            let verdict = self.qm_check.found(found, matches!(open, Open::QuickMenu(_)));
            super::super::vr_log::line(&format!("quick menu: tabs found {found:?} in the eye's picture, taken as {open:?}, looked after {:?}, verdict {verdict:?}", self.qm_check.why())); // i18n: not shown (a log's line)
            if let Some(verdict) = verdict {
                let hand = self.qm_sight_hand;
                self.buttons.apply_look(verdict, hand);
                if verdict == Verdict::There {
                    let result = self.buttons.open();
                    crate::mismatch::menu_event(&format!("menu correction source eye hand {hand:?} tabs {found:?} prior {open:?} result {result:?}")); // i18n: not shown (diagnostics)
                }
            }
        }
        let hand = match open {
            Open::QuickMenu(hand) => Some(hand),
            Open::Closed | Open::Wheel(_) => self.buttons.last_hand(),
        };
        // Invisible predictions skip the normal rendered-menu idle path.
        if matches!(open, Open::Wheel(_)) && !self.buttons.said_by_person && !self.wheel_check.visible(now)
            && now.saturating_duration_since(self.pointing_since) >= IDLE_OPEN {
            self.buttons.reset_because("wheel out of sight for IDLE_OPEN"); // i18n: not shown (diagnostics)
            return;
        }
        if self.buttons.open() != open || self.qm_sight.as_ref().is_some_and(|s| s.busy) {
            return;
        }
        let tabs = cx.snap.settings.orbit.around_quick_menu() && self.qm_check.look_now(now);
        let (hand, wheel) = match open {
            Open::Wheel(h) if !tabs && self.wheel_check.due(now) => (h, Some(now)),
            _ if tabs => (match hand { Some(h) => h, None => return }, None),
            _ => return,
        };
        let mut poses = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut poses);
        let role = if hand == 0 { ControllerRole::LeftHand } else { ControllerRole::RightHand };
        let Some(device) = cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid) else { return };
        if !poses[0].pose_is_valid {
            return;
        }
        let grip = &poses[device as usize].device_to_absolute;
        let plane = if wheel.is_some() {
            self.wheel_check.ask(now);
            let on = if self.wheel_huds[hand].is_some() { &poses[0].device_to_absolute } else { grip };
            self.wheel_plane(on, hand, wheel_scale(self.wheel_fractions[hand], 1.0))
        } else {
            quick_menu_plane(grip, hand, &self.tune, cx.snap.settings.orbit.vr_size)
        };
        let eye = space::compose(&poses[0].device_to_absolute, &cx.steamvr.eye_to_head(vr::compositor::Eye::Left));
        let raw = cx.steamvr.projection_raw(vr::compositor::Eye::Left);
        if self.qm_sight.is_none() {
            let Ok(compositor) = cx.steamvr.compositor() else { return };
            self.qm_sight = Some(Sight::start(compositor.mirror_source(), cx.steamvr.dxgi_adapter_index()));
        }
        if let Some(sight) = self.qm_sight.as_mut() {
            sight.ask(Ask { eye, raw, plane, wheel });
            (self.qm_sight_asked, self.qm_sight_hand) = (Some(now), Some(hand));
        }
    }

    fn show(&mut self, cx: &mut Cx<'_, '_>, quads: &[(Quad, Placed)], placing: &[Placing]) -> Option<Duration> {
        let (overlay, presenter) = (cx.overlay, &mut *cx.presenter);
        // The sheet's back and its page are one picture, shown by the back's overlay.
        let page_at = self.panels.all().find(|p| p.zone == Zone::SheetBack).zip(self.panels.takeover.as_ref()).and_then(|(back, page)| page_row(back, page));
        let mut short = false;
        let mut sheet_presented: Option<Duration> = None;
        if page_at.is_none() {
            self.sheet.leave();
            #[cfg(windows)]
            if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
                gpu.clear_caches();
            }
        }

        let mut handled_by_gpu = false;
        // The GPU sheet is used only while SteamVR takes our textures from the presenter's device: while that device is lost or refused (raw
        // pixels for a while), or the GPU sheet is switched off, the sheet goes the processor's way, as before.
        #[cfg(windows)]
        let device_now = if page_at.is_some() && !self.gpu_sheet_failed && !super::gpu_sheet::switched_off() { presenter.d3d11() } else { None };
        #[cfg(windows)]
        {
            let on_gpu = device_now.is_some();
            if on_gpu != self.gpu_sheet_used {
                // From one way to the other: the way taken now paints the sheet whole (the other's picture of it is not this one's).
                self.gpu_sheet_used = on_gpu;
                self.sheet.leave();
                for p in self.panels.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
                    p.dirty = true;
                    p.painted = false;
                }
                if let Some(p) = self.panels.takeover.as_mut() {
                    p.dirty = true;
                    p.painted = false;
                }
                if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
                    gpu.clear_caches();
                }
            }
        }
        #[cfg(windows)]
        if let (Some(top), Some((dev, ctx))) = (page_at, device_now) {
            {
                {
                    let dev_id = windows::core::Interface::as_raw(&dev) as usize;
                    if self.gpu_sheet.as_ref().is_none_or(|(id, _)| *id != dev_id) {
                        match super::gpu_sheet::GpuSheetRenderer::new(dev.clone(), ctx.clone()) {
                            Ok(r) => self.gpu_sheet = Some((dev_id, r)),
                            Err(e) => {
                                super::super::vr_log::line(&format!("vr gpu sheet unavailable, falling back to CPU painter: {e}")); // i18n: not shown (a log's line)
                                self.gpu_sheet = None;
                                self.gpu_sheet_failed = true;
                            }
                        }
                    }
                }
            }
            if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
                let sheet_began = Instant::now();
                let mut not_shown = Vec::new();
                let (handles, refused, key, handed) = (&mut self.handles, &mut self.refused, &self.key, &mut self.handed);
                let painted = self.panels.paint_vr_gpu(
                    cx.snap,
                    top,
                    |panel, changed| {
                        if matches!(panel.zone, Zone::SheetBack | Zone::Takeover) {
                            return;
                        }
                        let handle = part_handle(&mut *handles, &mut *refused, overlay, key, panel.zone, &mut short);
                        let shown = handle != 0 && presenter.show_part(overlay, handle, panel.pixels(), panel.px[0], panel.px[1], changed);
                        count_handed(&mut *handed, panel.zone, shown);
                        if !shown {
                            not_shown.push(panel.zone);
                        }
                    },
                    gpu,
                );
                self.panels.not_presented(&not_shown);
                match painted {
                    Ok(updated) => {
                        let to_present = updated.or_else(|| {
                            if !self.sheet_unshown {
                                return None;
                            }
                            let back_px = self.panels.list.iter().find(|p| p.zone == Zone::SheetBack)?.px;
                            let page_px = self.panels.takeover.as_ref()?.px;
                            (gpu.has_back(back_px) && gpu.has_page(page_px)).then_some((top, back_px))
                        });
                        if let Some((compose_top, back_px)) = to_present {
                            let handle = part_handle(&mut self.handles, &mut self.refused, overlay, &self.key, Zone::SheetBack, &mut short);
                            let shown = handle != 0
                                && presenter.present_rendered(overlay, handle, back_px[0], back_px[1], |_, _, dst| {
                                    gpu.compose_vr_sheet(dst, compose_top)
                                }) == Some(true);
                            self.sheet_unshown = !shown;
                            count_handed(&mut self.handed, Zone::SheetBack, shown);
                            if shown {
                                sheet_presented = Some(sheet_began.elapsed());
                            }
                        }
                        handled_by_gpu = true;
                    }
                    Err(e) => {
                        super::super::vr_log::line(&format!("vr gpu sheet render failed, falling back to CPU painter: {e}")); // i18n: not shown (a log's line)
                        self.gpu_sheet = None;
                        self.gpu_sheet_failed = true;
                        for p in self.panels.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
                            p.dirty = true;
                            p.painted = false;
                        }
                        if let Some(p) = self.panels.takeover.as_mut() {
                            p.dirty = true;
                            p.painted = false;
                        }
                    }
                }
            }
        }

        if !handled_by_gpu {
            let (handles, refused, key, handed) = (&mut self.handles, &mut self.refused, &self.key, &mut self.handed);
            let worker_sheet = self.panels.stage.async_pages && page_at.is_some();
            let sheet = &mut self.sheet;
            let mut not_shown = Vec::new();
            let sheet_began = Instant::now();
            self.panels.paint(cx.snap, |panel, changed| {
                if let (Some(top), Zone::SheetBack | Zone::Takeover) = (page_at, panel.zone) {
                    if worker_sheet { return; }
                    match panel.zone {
                        Zone::SheetBack => sheet.back(panel.pixels(), panel.px, top, changed),
                        _ => sheet.page(panel.pixels(), panel.px, top, changed),
                    }
                    return;
                }
                // A newly opened sheet gets its back on the next layout turn; wait for that
                // rather than submitting its page as a second, overlapping overlay.
                if panel.zone == Zone::Takeover { return; }
                let handle = part_handle(&mut *handles, &mut *refused, overlay, key, panel.zone, &mut short);
                let shown = handle != 0 && presenter.show_part(overlay, handle, panel.pixels(), panel.px[0], panel.px[1], changed);
                count_handed(&mut *handed, panel.zone, shown);
                if !shown {
                    not_shown.push(panel.zone);
                }
            });
            self.panels.not_presented(&not_shown);
            if worker_sheet { if let Some(picture) = self.panels.take_sheet_picture() { self.sheet.adopt(picture); } }
            if let Some(top) = page_at.filter(|_| !worker_sheet) {
                if !self.sheet.page {
                    if let Some(page) = self.panels.takeover.as_ref().filter(|p| p.painted) {
                        self.sheet.page(page.pixels(), page.px, top, [0, 0, page.px[0], page.px[1]]);
                    }
                }
            }
            if let Some(changed) = self.sheet.changed.take() {
                let handle = part_handle(&mut self.handles, &mut self.refused, overlay, &self.key, Zone::SheetBack, &mut short);
                let shown = handle != 0 && presenter.show_part(overlay, handle, self.sheet.pixels(), self.sheet.px[0], self.sheet.px[1], changed);
                count_handed(&mut self.handed, Zone::SheetBack, shown);
                // Not taken: what changed is kept and handed over again next turn, and until it shows the sheet takes no press (its
                // controls are the new picture's, what shows is the old one: verify2).
                self.sheet_unshown = sheet_unshown_after(shown, changed, &mut self.sheet.changed);
                if shown {
                    sheet_presented = Some(sheet_began.elapsed());
                }
            }
        }
        if short {
            let gone = self.give_back_hidden(overlay, presenter);
            super::super::vr_log::line(&format!("overlay: SteamVR's slots are all taken; {gone} hidden parts of ours gave theirs back")); // i18n: not shown (a log's line)
        }
        // Width, place, alpha and whether it shows told only when they differ from what this overlay was last told (SteamVR keeps
        // them, hidden or not: LIGHT-VR-5, DOV-27).
        let parts = quads.iter().zip(placing).filter_map(|((quad, placed), place)| {
            let panel = self.panels.all().find(|p| p.zone == placed.zone)?;
            let wanted = if part_shows(panel) {
                let transform = match place {
                    Placing::At(transform) => *transform,
                    Placing::Room => quad.transform,
                };
                Wanted::Shown { width: quad.width, transform, alpha: panel.appear.alpha() }
            } else {
                Wanted::Hidden
            };
            Some((panel.zone, wanted))
        });
        let parts: Vec<_> = parts.collect();
        // "None" asks for none of it.
        if self.closing.playing() || crate::overlay::closing::Look::of(cx.snap).is_some() {
            let showing: Vec<Zone> = parts.iter().filter(|(_, w)| matches!(w, Wanted::Shown { .. })).map(|(z, _)| *z).collect();
            self.leave_with_effect(cx, &showing);
        }
        let going = self.leaving_as_they_are();
        let parts = parts.into_iter().filter(|(z, _)| !going.iter().any(|(g, _)| g == z)).chain(going.iter().copied());
        for zone in tell_parts(cx.overlay, &mut self.sent, &self.handles, parts) {
            if matches!(zone, Zone::CameraPeople | Zone::CameraWorld | Zone::CameraQr) {
                super::super::vr_log::line(&format!("camera first shown: ns={}, zone={:?}, provisional={}", orbiters_core::clock::now_ns(), zone, self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured())); // i18n: not shown (diagnostics)
            }
        }
        let up: Vec<Zone> = self.panels.all().map(|p| p.zone).collect();
        self.give_back_camera_parts(cx, &up);
        sheet_presented
    }

    fn release_closed_triggers(&mut self, cx: &mut Cx<'_, '_>) {
        if self.camera_triggers.iter().any(|t| t.captured()) || self.panel_press.contains(&true) {
            super::super::vr_log::line(&format!("trigger release: closed during a press, hands {:?}", self.block.blocked())); // i18n: not shown (diagnostics)
        }
        self.camera_triggers = Default::default();
        self.panel_press = [false; 2];
        self.trigger_owner = [None; 2];
        self.block.release();
        cx.actions.set_block([false; 2]);
    }

    /// The menu's parts that show and are not `up` any more go with the effect chosen, if one is and they are a menu closed. Also gets ready
    /// for that while a menu is up, and lets the effect go where its menu is back.
    fn leave_with_effect(&mut self, cx: &mut Cx<'_, '_>, up: &[Zone]) {
        if self.closing.playing() && (self.left.iter().any(|z| up.contains(z)) || a_menu_comes(&self.sent, up)) {
            self.closing.end(cx.overlay, cx.presenter);
            // Those not up again are hidden with the rest of this turn.
            self.leaving.clear();
            self.left.clear();
        }
        let Some(look) = crate::overlay::closing::Look::of(cx.snap) else { return };
        let mut gone: Vec<Zone> = leaving(&self.sent, up).into_iter().filter(|z| !self.leaving.contains(z)).collect();
        // Each with where SteamVR shows it.
        let part = |z: &Zone| {
            let told = self.sent.0.get(z)?;
            let on = self.riding.device().filter(|_| self.riding.rides(*z));
            Some(crate::overlay::closing::Part { handle: told.handle, at: told.transform.0?, width_m: told.width.0?, alpha: told.alpha.0?, on, pieces: self.pieces.get(z).cloned().unwrap_or_default() })
        };
        gone.retain(|z| part(z).is_some());
        let parts: Vec<_> = gone.iter().filter_map(part).collect();
        if gone.is_empty() {
            self.pieces.clear();
            if look.fireworks {
                self.pieces.extend(self.panels.all().filter(|p| up.contains(&p.zone)).map(|p| (p.zone, crate::overlay::closing::pieces(p.items.iter().map(|i| i.rect), p.logical))));
            }
            if up.iter().any(|z| !Zone::CAMERA.contains(z)) {
                self.closing.prepare(cx.overlay, cx.presenter, cx.steamvr, look);
            }
            return;
        }
        // What another closing left up goes now.
        for zone in std::mem::take(&mut self.leaving) {
            self.hide_part(cx.overlay, zone);
        }
        let unit = self.plane.map_or(super::standalone::UNIT_M, |p| p.unit);
        if self.closing.begin(cx.overlay, cx.presenter, &parts, unit, look, Instant::now()) {
            self.left.clone_from(&gone);
            self.going = self.riding.of(&gone);
            // From the way the menu goes; from here on its own.
            self.effect_way = self.menu_way;
            self.leaving = gone;
            // It moves in this turn too, as it would have open.
            self.ride_on(cx);
        } else {
            self.left.clear();
        }
    }

    /// The closed parts whose overlays stay up until their picture is in their place, as SteamVR shows them, and still on their hand.
    fn leaving_as_they_are(&self) -> Vec<(Zone, Wanted)> {
        self.leaving
            .iter()
            .filter_map(|z| {
                let told = self.sent.0.get(z)?;
                Some((*z, Wanted::Shown { width: told.width.0?, transform: self.going.at(*z).or(told.transform.0)?, alpha: told.alpha.0? }))
            })
            .collect()
    }

    /// What closed goes on with the hand it was on, by the way the open menu goes there: its pictures, and its own overlays until those are there.
    fn ride_on(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(device) = self.going.device() else { return };
        let now = Instant::now();
        let mut ahead = [Pose::default(); MAX_DEVICES];
        // No menu of VRChat's is beside it any more: on the controller whichever part it was, unless the room is as even.
        let photons = self.photons(cx.steamvr);
        let leads = self.effect_way.turn(true, cx.frame, cx.game_frame, photons, cx.prediction, now);
        let hand = if let Some(menu) = self.going.held() {
            // As it is carried while open ([`Standalone::carry`]).
            self.going_on = device_ahead(cx.steamvr, cx.prediction, device);
            cx.steamvr.predicted_poses(Universe::Standing, cx.prediction, &mut ahead);
            let pose = |d: u32| ahead.get(d as usize).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
            let hands = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| cx.steamvr.controller_index(role).and_then(pose));
            pose(0).filter(|head| menu.carry(hands, head)).and_then(|_| menu.frame())
        } else {
            if let Some(by) = led_otherwise(cx.steamvr, &leads, device) {
                self.going.carry(&by);
            }
            self.going_on = leads.hand.and_then(|lead| device_ahead(cx.steamvr, lead, device));
            cx.steamvr.predicted_poses(Universe::Standing, leads.law, &mut ahead);
            ahead.get(device as usize).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute)
        };
        self.going.step(hand.as_ref(), now.duration_since(self.born).as_secs_f32(), now);
        for (zone, wanted) in self.leaving_as_they_are() {
            if let Some(told) = self.sent.0.get_mut(&zone) {
                told.carrier = self.going_on;
            }
            if let Some(handle) = self.handles.get(&zone) {
                tell_part(cx.overlay, &mut self.sent, zone, *handle, wanted);
            }
        }
        let (left, going) = (&self.left, &self.going);
        self.closing.follow(cx.overlay, now, self.going_on, |n| going.at(*left.get(n)?));
    }

    fn hide_part(&mut self, overlay: &vr::Overlay, zone: Zone) {
        if let Some(handle) = self.handles.get(&zone) {
            tell_part(overlay, &mut self.sent, zone, *handle, Wanted::Hidden);
        }
    }

    /// The closing effect's turn: its next picture, and the closed parts' overlays down once its first is there.
    fn closing_turn(&mut self, cx: &mut Cx<'_, '_>) {
        let open = self.buttons.open();
        // Also where our parts are hidden on the menu that opens, and nothing of ours says so (seen in VR: the wheel with its ring hidden).
        if vrchat_menu_opens(std::mem::replace(&mut self.effect_open, open), open) && self.closing.playing() {
            self.closing.end(cx.overlay, cx.presenter);
            for zone in std::mem::take(&mut self.leaving) {
                self.hide_part(cx.overlay, zone);
            }
        }
        if self.closing.playing() {
            self.ride_on(cx);
        }
        if self.closing.step(cx.overlay, cx.presenter, Instant::now()) == crate::overlay::closing::Now::HideParts {
            for zone in std::mem::take(&mut self.leaving) {
                self.hide_part(cx.overlay, zone);
            }
        }
        if !self.closing.playing() {
            self.left.clear();
            self.going.clear();
            self.going_on = None;
        }
    }

    /// From the headset's vsync to its light.
    fn photons(&mut self, steamvr: &vr::Client) -> f32 {
        *self.photons.get_or_insert_with(|| steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| (0.0..0.1).contains(s)).unwrap_or(0.0))
    }

    /// The keyboard's turn: up for the field that is typed in, under its page, among the menus as they lie at rest. Says whether it is there.
    #[allow(clippy::too_many_arguments)]
    fn keyboard_turn(&mut self, cx: &Cx<'_, '_>, menu: Option<Around>, standalone: bool, sheet_up: bool, page: f32, head: &Matrix34, dt: f32) -> bool {
        let field = self.panels.keyboard_for().filter(|_| self.aligning.is_none());
        let gone = !self.keyboard.visible();
        if field.is_none() && gone {
            self.keyboard.typed.turn(None, Default::default(), None, Default::default(), gone, dt);
            return false;
        }
        let Some(plane) = self.plane else { return false };
        let (mut pages, mut menus) = (Vec::new(), Vec::new());
        for part in self.panels.all().filter(|p| p.shown && !Zone::CAMERA.contains(&p.zone)) {
            let sheet = matches!(part.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
            let on = if sheet { self.takeover_plane.unwrap_or(plane) } else { plane };
            let quad = on.quad(&clear_of_sheet_at(part.placed, sheet_up, page), 0.0, near(part.zone, sheet_up));
            match part.zone {
                Zone::Takeover => pages.insert(0, quad),
                Zone::SheetBack => pages.push(quad),
                _ => menus.push(quad),
            }
        }
        // VRChat's wheel round its plane, and its camera's panel.
        let around = |plane: &Plane, [width, height]: [f32; 2]| Quad { transform: plane.frame, width: width * plane.unit, height: height * plane.unit };
        if menu == Some(Around::Wheel) && !standalone {
            menus.push(around(&plane, [218.0, 218.0]));
        }
        menus.extend(self.camera_plane_now.as_ref().map(|camera| around(camera, camera_track::PANEL_SIZE)));
        let scene = super::keyboard::place::Scene { head: *head, page: &pages, menus: &menus, size: cx.snap.settings.orbit.vr_size * if standalone { self.standalone.size().clamp(0.85, 1.6) } else { 1.0 } };
        let now = super::keyboard::place::Now { typed_on: false, carried: standalone && self.standalone.held().is_some(), at_once: cx.snap.settings.reduce_motion };
        self.keyboard.typed.turn(field, self.panels.stage.host.menu.layout, Some(&scene), now, gone, dt);
        field.is_some()
    }

    /// "Grab to drag" ends: the tools stay where they are, for the avatar worn.
    fn let_go_of_the_tools(&mut self) {
        if let Some((m, rad)) = self.tools_drag.end() {
            super::super::vr_log::line(&format!("camera tools: dragged by hand, now {:.0} mm and {:.0}° from where they would stand", m * 1000.0, rad.to_degrees())); // i18n: not shown (diagnostics)
            self.save_tools();
        }
    }

    /// The size two hands gave the menu that stands in the room, in the settings once they let go; one the settings bring is taken.
    fn keep_stand_size(&mut self, cx: &Cx<'_, '_>) {
        let set = cx.snap.settings.orbit.stand_size();
        let [seen, told] = &mut self.stand_size;
        if seen.replace(set) != Some(set) {
            self.standalone.set_size(set);
            *told = Some(set);
            return;
        }
        let size = self.standalone.size();
        if !self.standalone.in_both() && told.is_none_or(|told| (told - size).abs() > 0.0005) {
            *told = Some(size);
            cx.backend.patch_settings(serde_json::json!({ "orbit": { "vr_stand_size": size } }));
            super::super::vr_log::line(&format!("standalone menu: {:.0} % of its size, by both hands", size * 100.0)); // i18n: not shown (a log's line)
        }
    }

    /// Each hand's finger at this turn: at which of our parts, before or through its face. Not at those on the hand itself, nor at any while a hand moves
    /// the menu, and VRChat's camera has its own rules.
    fn fingers_turn(&mut self, cx: &Cx<'_, '_>, seen: &[(Quad, Placed)], open: Open, standalone: bool, lasers: [Option<Matrix34>; 2]) -> [Option<fingers::Touch<Touched>>; 2] {
        if cx.input_read {
            self.index_tips = cx.actions.index_tips(cx.steamvr, cx.prediction, lasers);
        }
        let moved = standalone && self.standalone.held().is_some();
        let parts: Vec<_> = seen
            .iter()
            .filter(|(quad, part)| !moved && quad.width > 0.0 && !Zone::CAMERA.contains(&part.zone) && sheet_pressable(part.zone, self.sheet_unshown))
            .map(|(quad, part)| fingers::Face { key: Touched::Part(part.zone), quad: *quad, keys: false })
            .collect();
        let keys = self.keyboard.typed.at().filter(|_| !moved && self.keyboard.takes()).map(|quad| fingers::Face { key: Touched::Keys, quad, keys: true });
        #[cfg(test)]
        {
            self.faces_for_tests = parts.iter().copied().chain(keys).collect();
        }
        std::array::from_fn(|h| {
            let own = matches!(open, Open::Wheel(hand) | Open::QuickMenu(hand) if hand == h);
            let faces: Vec<_> = parts.iter().filter(|_| !own).copied().chain(keys).collect();
            self.fingers[h].step(self.index_tips[h], lasers[h].map(|tip| space::ray(&tip)), &faces)
        })
    }

    /// Our own menus: what was pressed on them, what the wheel's thumb and trigger choose, and lining up, which has both hands to itself.
    fn before_turn(&mut self, cx: &mut Cx<'_, '_>, worn: super::before::Worn, reads: &super::super::actions::MenuReads) {
        use super::before::{Shown, Wheel};
        // (With our own Quick Menu off, its row is under the menu asked for by itself.)
        let row_stands = !cx.snap.settings.orbit.around_quick_menu();
        let triggers = cx.actions.orbit_triggers(cx.steamvr, cx.actions.blocked_active());
        if let Some(line) = self.before.lining_up.as_mut() {
            let held = reads.levels().unwrap_or(self.buttons.down);
            self.buttons.down = held;
            match line.step(triggers, held, worn.calibrating) {
                Some(asks) => {
                    self.before.clicks |= asks.first().is_some_and(|a| *a != super::before::Ask::Leave);
                    self.before.asks.extend(asks);
                    self.before.lining_up = None;
                    cx.actions.set_block([false; 2]);
                }
                None => cx.actions.set_block([true; 2]),
            }
        }
        let picked = std::mem::take(&mut self.panels.before_picked);
        for pick in picked {
            if let Some((_, wheel)) = self.before.wheel.as_mut() {
                wheel.chose(Some(pick));
            }
            self.before_chosen(pick, worn, cx.snap);
        }
        match self.buttons.open() {
            Open::Wheel(hand) if !self.panels.sheet_open() => {
                if self.before.wheel.is_none_or(|(was, _)| was != hand) {
                    self.before.wheel = Some((hand, Wheel::opened(triggers[hand])));
                }
                let stick = cx.input_read.then(|| *cx.pads.get_or_insert_with(|| cx.actions.sticks(cx.steamvr))).flatten().map(|pads| [pads.sticks[hand].x, pads.sticks[hand].y]);
                let flick = self.before.flick;
                if let Some(pick) = stick.and_then(|stick| self.before.wheel.as_mut()?.1.step(&worn, stick, triggers[hand], flick, Instant::now())) {
                    let asked = self.before.asks.len();
                    self.before_chosen(pick, worn, cx.snap);
                    self.before.clicks |= self.before.asks.len() > asked;
                }
            }
            _ => self.before.wheel = None,
        }
        let (page, lit) = self.before.wheel.map(|(_, w)| (w.page, w.lit)).unwrap_or_default();
        let row = matches!(self.buttons.open(), Open::QuickMenu(_)) || self.stands_open() && row_stands;
        self.panels.set_before(Some(Shown { worn, page, lit, row, ways: cx.snap.steamvr.space.calibrates() }));
    }

    fn before_chosen(&mut self, pick: super::before::Pick, worn: super::before::Worn, snap: &Snapshot) {
        use super::before::{Ask, LiningUp, Pick};
        match pick {
            Pick::Mirror => self.before.asks.push(Ask::Mirror(!worn.mirror)),
            Pick::Calibrate if self.before.lining_up.is_none() => {
                let (line, asks) = LiningUp::begin(&worn, self.buttons.down);
                self.before.lining_up = Some(line);
                self.before.asks.extend(asks);
                // Nothing stands between the person and their avatar.
                self.buttons.reset_because("the trackers are lined up"); // i18n: not shown (a menu mismatch report's line)
                if self.stands_open() {
                    self.standalone.close();
                    self.panels.close_sheet();
                }
            }
            // (By the thumb. A laser on it presses its page, as in the row.)
            Pick::VrSettings => self.panels.act(super::panels::Action::Page(orbiters_n4n0_core::menu::Target::Tracking), snap, &mut Default::default()),
            Pick::Calibrate | Pick::Trackers | Pick::Options | Pick::Back => {}
        }
    }

    /// Lining up ends with nothing taken: the headset is off, or SteamVR's dashboard is up.
    fn leave_lining_up(&mut self) {
        if let Some(line) = self.before.lining_up.take() {
            self.before.asks.extend(line.leave());
        }
    }

    /// VRChat has an instance, or the avatar went: what of our own menus is open goes as any menu closed does, and no button stays taken.
    fn leave_before(&mut self, cx: &mut Cx<'_, '_>) {
        self.leave_lining_up();
        self.before = Before { flick: self.before.flick, asks: std::mem::take(&mut self.before.asks), ..Before::default() };
        cx.actions.set_block([false; 2]);
        self.close(cx, true);
        self.panels.set_before(None);
        self.panels.before_picked.clear();
        self.buttons.reset_because("our own menus gave way to VRChat's"); // i18n: not shown (a menu mismatch report's line)
    }

    /// Our own menus have the sticks (the wheel's thumb, a page that scrolls), or the person stands still for them.
    pub(in crate::overlay) fn holds_the_person(&self) -> bool {
        self.buttons.open() != Open::Closed || self.panels.sheet_open() || self.keyboard.visible() || self.takes_triggers()
    }

    /// Lining up has both triggers: they are taken with no part of ours in view.
    pub fn takes_triggers(&self) -> bool {
        self.before.lining_up.is_some()
    }

    /// `with_effect`: closed by the person, not gone with the headset, the dashboard or a loading world: its picture may burn, all the rest is
    /// as at once as without.
    fn close(&mut self, cx: &mut Cx<'_, '_>, with_effect: bool) {
        if with_effect {
            self.leave_with_effect(cx, &[]);
        } else {
            self.closing.end(cx.overlay, cx.presenter);
            self.leaving.clear();
            self.left.clear();
        }
        #[cfg(windows)]
        self.panels.video_visibility(cx.snap, true, false);
        self.sheet.leave();
        #[cfg(windows)]
        if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
            gpu.clear_caches();
        }
        self.camera_squeezes = Default::default();
        self.keyboard.close(cx.overlay);
        self.ends.destroy(cx.overlay, Some(cx.presenter));
        self.release_closed_triggers(cx);
        self.let_go_of_the_tools();
        self.tools_grip = [false; 2];
        self.grip_block.release();
        cx.actions.set_grip_block([false; 2]);
        self.grip_was = [false; 2];
        self.panels.set_open(None, Vec::new(), cx.snap);
        self.panels.menu_turn(cx.snap);
        let going = self.leaving_as_they_are();
        tell_parts(cx.overlay, &mut self.sent, &self.handles, going.into_iter());
        self.give_back_camera_parts(cx, &[]);
        self.camera_jelly.clear();
        for hand in 0..2 {
            self.lasers.update(cx.overlay, cx.presenter, hand, None);
        }
        self.plane = None;
        self.takeover_plane = None;
        self.jelly.clear();
        self.active = None;
        self.trigger_was = [true; 2];
        self.last_shown = false;
    }
}

#[cfg(all(test, windows))]
mod fingers_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod camera_layout4;
#[cfg(test)]
mod camera_layout6;
#[cfg(test)]
mod camera_caption;
#[cfg(test)]
mod input_poll;

/// What the camera's turn knows of placing the tools on VRChat's camera, as [`calibration_to_panels`] takes it.
#[derive(Clone, Copy, Debug)]
pub(in crate::overlay) struct CalibrationNow {
    /// The tools stand on the panel's right.
    pub right: bool,
    /// Settings' "Find the camera on screen" is on and has not seen the panel yet.
    pub finding: bool,
    /// The camera's tools show.
    pub tools_shown: bool,
    /// What VRChat's own word of its camera says of the copy ([`crate::overlay::orbit::camera_reckon::Resync::drift`]).
    pub drift: crate::overlay::orbit::camera_reckon::Drift,
}

impl CalibrationNow {
    /// From the turn: Settings' switches, the side, whether a picture reader looks for the panel and has seen it, whether the tools show, and
    /// what VRChat's word of its camera says. "Finding" needs "Find the camera on screen" on: a reader that only measures N4N0's marks at an
    /// opening says nothing.
    pub(in crate::overlay) fn new(settings: &orbiters_core::settings::OrbitSettings, right: bool, watching: bool, panel_seen: bool, tools_shown: bool, drift: crate::overlay::orbit::camera_reckon::Drift) -> Self {
        Self { right, finding: settings.camera_pattern && watching && !panel_seen, tools_shown, drift }
    }
}

/// What the camera's turn tells the panels of placing and calibration (batch 1227 D round 3; owner, 2026-12-19: "normal usage requires no setup
/// or calibration", no popup about it). Only the side, whether the round Line up button is among the tools (they show), and "Finding" with
/// Settings' power-user switch on. Nothing of VRChat's word of its camera, of a measure or of the avatar's marks reaches them: whatever
/// [`CalibrationNow::drift`] says, nothing is offered and nothing is said; the copy is corrected silently where VRChat's poses allow
/// (`camera_reckon::Resync`) and stays as it is otherwise. Returns whether the copy parts from VRChat's word, for the log alone.
pub(in crate::overlay) fn calibration_to_panels(panels: &mut Panels, now: CalibrationNow) -> bool {
    panels.camera_tracking(now.right, now.finding);
    panels.camera_line_up_state(now.tools_shown);
    now.tools_shown && now.drift == crate::overlay::orbit::camera_reckon::Drift::Unsure && panels.camera_line_up_now() != crate::overlay::orbit::panels::LineUp::On
}
