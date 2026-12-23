//! VRChat camera tracking, stereo measurement, grab-reposition, resync, and line-up turns.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::backend::Ctl;
#[allow(unused_imports)]
use crate::overlay::actions::Actions;
#[allow(unused_imports)]
use crate::overlay::floating::laser::{self, Lasers};
#[allow(unused_imports)]
use crate::overlay::floating::space::{self, Quad, V3};
#[allow(unused_imports)]
use crate::overlay::orbit::block::{Block, HandNow, Stuck};
#[allow(unused_imports)]
use crate::overlay::orbit::camera_frames::{CameraWatch, Source};
#[allow(unused_imports)]
use crate::overlay::orbit::camera_track;
use crate::overlay::orbit::panel_spot;
#[allow(unused_imports)]
use crate::overlay::orbit::zones::{self, Around, Placed, Zone};
#[allow(unused_imports)]
use crate::overlay::orbit::Panels;
#[allow(unused_imports)]
use crate::overlay::Presenter;
#[allow(unused_imports)]
use crate::state::{OrbitStatus, Snapshot};
#[allow(unused_imports)]
use egui::Pos2;
#[allow(unused_imports)]
use orbiters_core::settings::VrMotion;
#[allow(unused_imports)]
use orbiters_i18n::mark;
#[allow(unused_imports)]
use orbiters_openvr::{self as vr, ControllerRole, Matrix34, Pose, Universe, MAX_DEVICES};
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use std::sync::Arc;
#[allow(unused_imports)]
use std::time::{Duration, Instant};

/// The status told with the camera's marks no longer asked for, when they were (CT1); else nothing to tell.
pub fn camera_marks_withdrawn(told: Option<&OrbitStatus>) -> Option<OrbitStatus> {
    told.filter(|t| t.camera_marks).map(|t| OrbitStatus { camera_marks: false, ..t.clone() })
}

/// VRChat's camera pose is its lens away from its panel: Flying, or N4N0 flies it for a 3D capture (which switches Flying on).
pub fn lens_flies(snap: &Snapshot) -> bool {
    snap.vrchat_camera_flying || (snap.capture.photo_3d && matches!(snap.capture.state, crate::state::CaptureState::Starting | crate::state::CaptureState::Recording | crate::state::CaptureState::Paused | crate::state::CaptureState::Stopping))
}

/// Whether the camera's grips go through the verification by the marks ([`crate::overlay::orbit::camera_reckon::Reckon::camera_step`]): Reposition on grab on, the
/// avatar not said to lack the marks, and the eyes' pictures readable for the camera (`readable`), or the person lining the tools up. Whether the
/// tools show is no part of it (CT2).
pub fn grips_verified(grab_reposition: bool, marks_said: Option<bool>, readable: bool, lining: bool) -> bool {
    grab_reposition && marks_said != Some(false) && (readable || lining)
}

/// One opening's measuring of the panel by the picture (Request 18, batch 1129 J).
#[derive(Clone, Debug, Default)]
pub struct Measuring {
    /// When it opened, and VRChat's left wrist and the head then (without the wrist the controller laid it, and nothing is kept for the next
    /// openings).
    pub opened: Option<Instant>,
    pub wrist: Option<Matrix34>,
    pub head: Option<Matrix34>,
    /// Laid by a fit an earlier opening measured for the avatar worn: shown at once.
    pub kept: bool,
    /// That fit was the person's own lining up: the picture does not overrule it (round 2: it is only compared, [`Fits::disagreed`]).
    pub by_person: bool,
    /// The picture's disagreement with it was counted at this opening.
    pub disagreement_counted: bool,
    /// The avatar worn at the opening, whose fit a measure is kept as.
    pub avatar: Option<String>,
    /// The person's lining up was checked against VRChat's first learnt poses at this opening (batch 1227 D round 2).
    pub offset_checked: bool,
    /// Sightings turned into corrections.
    pub correcting: crate::overlay::orbit::camera_reckon::Correcting,
    pub measured: bool,
    /// The avatar worn has N4N0's camera marks and the eyes' pictures can be read: the marks are read at the opening and the tools wait for
    /// them ([`SPAWN_MARKS_FOR`] at most), so that they first show on VRChat's panel, not at the fit's guess (batch 1213).
    pub awaiting_marks: bool,
    /// No marks to read: the eyes' picture is looked at for VRChat's panel itself, and the tools wait for it ([`panel_spot::WAIT`] at most), so
    /// that they never show beside or over the panel (batch 1235).
    pub awaiting_spot: bool,
    /// The tools showed at this opening: a reading after that eases them over; before, they appear where it put them.
    pub shown_once: bool,
    /// N4N0's marks saw the panel where it opened and that was kept for the avatar's next openings (batch 1227: once per opening).
    pub fit_kept_by_marks: bool,
    /// What placed the panel at this opening, if anything did: a reading of the marks (or of our markers at a press), or VRChat's outline (CT3).
    pub placed_by: Option<PlacedBy>,
}

/// What placed the camera's panel at an opening ([`Measuring::placed_by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedBy {
    /// A reading of the marks: N4N0's on the avatar, or our markers at a press.
    Marks,
    /// Two agreeing sightings of VRChat's panel outline.
    Outline,
}

impl Measuring {
    /// A reading of the marks placed the panel.
    pub fn marks_placed(&mut self) {
        self.measured = true;
        self.placed_by = Some(PlacedBy::Marks);
    }

    /// VRChat's outline placed the panel. While the marks are awaited it does not end the wait (CT3: two outline sightings before three marks
    /// votes showed the tools early and logged them as placed by the marks): its correction stays for the timeout, the marks still decide.
    pub fn outline_placed(&mut self) {
        if self.placed_by != Some(PlacedBy::Marks) {
            self.placed_by = Some(PlacedBy::Outline);
        }
        if !self.awaiting_marks {
            self.measured = true;
        }
    }

    /// VRChat said only now that the avatar worn has N4N0's marks (OSCQuery's answer came after the opening, CT3): the rest of the opening's
    /// window is read by them, once. What the tools showed stays shown. True when it armed.
    pub fn marks_answered_late(&mut self, now: Instant) -> bool {
        let within = self.opened.is_some_and(|at| now.saturating_duration_since(at) < crate::overlay::orbit::camera_reposition::AFTER_RELEASE);
        if self.awaiting_marks || !within || self.placed_by == Some(PlacedBy::Marks) {
            return false;
        }
        self.awaiting_marks = true;
        self.measured = false;
        true
    }

    /// The overlay was paused (SteamVR's dashboard, a loading screen, the menus off) with the camera open, and is back (CT1): with the marks
    /// readable, the panel is read again as at an opening, since it may have moved meanwhile; else as it was.
    pub fn resumed(&self, now: Instant, awaiting_marks: bool) -> Self {
        if !awaiting_marks {
            return self.clone();
        }
        Measuring { opened: Some(now), awaiting_marks, measured: false, shown_once: false, placed_by: None, correcting: Default::default(), ..self.clone() }
    }

    pub(super) fn reads_outline(&self, seen: Instant, lining: bool, on_marks: bool) -> bool {
        self.opened.is_some_and(|t| seen > t) && !lining && (self.by_person || !on_marks)
    }

    /// Whether the picture is still to be read for it.
    pub fn looking(&self) -> bool {
        // The quick reading of the opening first ([`Self::awaiting_spot`]): the slow outline reader only when it said nothing.
        !self.measured && self.placed_by.is_none() && !self.waiting_for_spot(Instant::now()) && self.opened.is_none_or(|at| at.elapsed() < LOOK_FOR)
    }

    /// Whether the tools show: from an opening's first frame (batch 1227; [`MEASURE_FOR`] is no longer waited).
    pub fn shown(&self, taken: bool, unreadable: bool) -> bool {
        self.shown_at(Instant::now(), taken, unreadable)
    }

    /// [`Self::shown`] at `now`. Batch 1227 (the owner: instantaneous): from the opening's first frame, at the best estimate there is
    /// (the fit kept for the hand and avatar, else the reckoning's model); the marks' or the outline's first reading corrects them with
    /// a glide ([`crate::overlay::orbit::camera_reposition::correction_glide`]). Batch 1213's wait for the marks
    /// ([`SPAWN_MARKS_FOR`]) is now only how long the opening reads them.
    /// Without the marks the best estimate was once 107 mm off, so there the eyes' picture says where the panel is first (batch 1235).
    pub fn shown_at(&self, now: Instant, taken: bool, unreadable: bool) -> bool {
        self.shown_once || self.measured || taken || unreadable || (self.opened.is_some() && !self.waiting_for_spot(now))
    }

    /// The tools wait for the eyes' picture to show VRChat's panel.
    pub fn waiting_for_spot(&self, now: Instant) -> bool {
        self.awaiting_spot && !self.measured && self.opened.is_some_and(|at| now.saturating_duration_since(at) < panel_spot::WAIT)
    }

    /// The marks are read for this opening's first placing now: the tools wait for it.
    pub fn reading_marks(&self, now: Instant) -> bool {
        self.awaiting_marks && !self.measured && self.opened.is_some_and(|at| now.saturating_duration_since(at) < SPAWN_MARKS_FOR)
    }

    /// The opening's own reading of the marks runs (the keeper's, as after a release): [`crate::overlay::orbit::camera_reposition::AFTER_RELEASE`] from it.
    pub fn spawn_window(&self, now: Instant) -> bool {
        self.awaiting_marks && self.opened.is_some_and(|at| now.saturating_duration_since(at) < crate::overlay::orbit::camera_reposition::AFTER_RELEASE)
    }
}

/// The keeper found the copy already on VRChat's panel by N4N0's marks: that is a placing by the marks for the opening's wait, also when the copy
/// was put there before (live check 2, batch 1214: back from a pause the marks confirmed the copy 330 ms in, but the copy was already on the
/// marks from before the pause, so the confirmation did not count and the tools showed only at the 1.2 s limit, said to be at the fit's place).
pub fn marks_confirmed(measuring: &mut Measuring, resync: &mut crate::overlay::orbit::camera_reckon::Resync) {
    if !resync.on_marks() {
        resync.repositioned();
    }
    measuring.marks_placed();
}

/// How far within the eye's view the tiles must lie, of its width: its very edge is not seen through the lens.
pub(super) const CAMERA_VIEW_MARGIN: f32 = 0.1;
pub(super) const CAMERA_LOOKS_TO_SHOW: u32 = 1;

/// A short search can only be extended by a fresh stereo measurement.
/// A hand grip or a predicted pose must never extend the evidence.
#[derive(Default)]
pub(in crate::overlay::orbit) struct CameraSearch {
    pub(super) since: Option<Instant>,
    pub(super) until: Option<Instant>,
}

impl CameraSearch {
    pub fn begin(&mut self, now: Instant) {
        self.since = Some(now);
        self.until = Some(now + Duration::from_secs(3));
    }

    pub fn active(&self, now: Instant) -> bool {
        self.until.is_some_and(|end| now < end)
    }

    pub fn confirm(&mut self, now: Instant, stereo: Option<Instant>, settled: bool) -> bool {
        if !self.active(now) || !settled { return false; }
        let (Some(since), Some(until), Some(at)) = (self.since, self.until, stereo) else { return false };
        if at < since || now.saturating_duration_since(at) >= Duration::from_millis(600) { return false; }
        self.until = Some(until.max(at + Duration::from_secs(2)));
        true
    }
}

/// What became of the camera panel's looks, said in `vr-test.log` once a second while anything happens: every look that places no tiles says why,
/// so one read of the log explains a camera without tools (Enzo, 2026-11-13: "I don't see the camera overlay appear at all", with nothing in the log saying why).
#[derive(Default)]
pub(super) struct CameraVerdicts {
    pub(super) logged: crate::overlay::vr_log::Every,
    pub(super) accepted: [u32; 3],
    pub(super) rejected: Vec<(&'static str, u32)>,
    pub(super) stereo_unused: Vec<(&'static str, u32)>,
    pub(super) glyphs_only: u32,
    pub(super) before_reset: u32,
    pub(super) no_head: u32,
    pub(super) hidden: Vec<(String, u32)>,
}

impl CameraVerdicts {
    pub(super) fn bump<K: PartialEq>(list: &mut Vec<(K, u32)>, key: K) {
        if let Some((_, n)) = list.iter_mut().find(|(k, _)| *k == key) { *n += 1; } else { list.push((key, 1)); }
    }
    pub(super) fn verdict(&mut self, verdict: &camera_track::Verdict, perspective: bool) {
        match verdict.accepted {
            Ok(accepted) => self.accepted[accepted.width_from as usize] += 1,
            Err(_) if !perspective => self.glyphs_only += 1,
            Err(why) => Self::bump(&mut self.rejected, why),
        }
        if perspective {
            if let Some(why) = verdict.stereo { Self::bump(&mut self.stereo_unused, why); }
        }
    }
    pub(super) fn hidden(&mut self, why: String) { Self::bump(&mut self.hidden, why); }
    /// A line once a second, if anything was counted; counting starts again after it.
    pub(super) fn line(&mut self) -> Option<String> {
        let quiet = self.accepted == [0; 3] && self.rejected.is_empty() && self.glyphs_only == 0 && self.before_reset == 0 && self.no_head == 0 && self.hidden.is_empty();
        if quiet || !self.logged.due(Duration::from_secs(1)) { return None; }
        let said = format!("camera looks: placed {} (stereo {}, earlier stereo width {}, usual width {}), rejected {:?}, stereo not used {:?}, glyphs only {}, older than a tracking reset {}, no head pose then {}, tools hidden {:?}", // i18n: not shown (diagnostics)
            self.accepted.iter().sum::<u32>(), self.accepted[0], self.accepted[1], self.accepted[2], self.rejected, self.stereo_unused, self.glyphs_only, self.before_reset, self.no_head, self.hidden);
        *self = Self { logged: std::mem::take(&mut self.logged), ..Self::default() };
        Some(said)
    }
}

pub(super) fn camera_takeover_view(turn: &mut Turn, menu_view: &mut bool, held: bool) {
    if *menu_view {
        *menu_view=false;
        if !held { turn.worlds.push(crate::overlay::worlds::Relayed::View(crate::overlay::worlds::panel::Action::Hide)); }
    }
}

impl OrbitVr {
    /// A press of the VR sandbox's inlet ([`SANDBOX_PRESS_PORT`]): the first shown item whose action reads `name`, at its middle.
    pub(super) fn sandbox_press(&mut self, name: &str, snap: &Snapshot) -> bool {
        // `hand <control>`: the hand player's controls, as a laser on them would press it.
        if let Some(words) = name.strip_prefix("hand ") {
            let asked = self.hand.sandbox_ask(words);
            crate::overlay::vr_log::line(&format!("sandbox press: hand {words} {}", if asked { "asked" } else { "not understood" })); // i18n: not shown (a log's line)
            return asked;
        }
        // `type <words>`: a search on N4N0's YouTube page, as its keyboard's letters then Search ask for it. (Not the panel's
        // `Action::Page`: that opens a page by its target, so each letter left the search for All tools.)
        if let Some(words) = name.strip_prefix("type ") {
            let asked = self.panels.sandbox_search(words, snap);
            crate::overlay::vr_log::line(&format!("sandbox press: search {words:?} {}", if asked { "asked" } else { "not asked: no page of the menu is up" })); // i18n: not shown (a log's line)
            return asked;
        }
        // `world <target>`: a target of the Worlds in 3D sheet (`Card(0)`, `ShowSmall`, `Back`), where it is now.
        if let Some(target) = name.strip_prefix("world ") {
            let sheet = self.panels.list.len();
            let Some((x, y)) = self.panels.stage.worlds.as_ref().and_then(|w| w.target_spot(target)) else {
                crate::overlay::vr_log::line(&format!("sandbox press: world {target} is not shown")); // i18n: not shown (a log's line)
                return false;
            };
            self.panels.hover(Some((sheet, Pos2::new(x, y))));
            let pressed = self.panels.press(snap);
            self.panels.release();
            crate::overlay::vr_log::line(&format!("sandbox press: world {target} at ({x:.0}, {y:.0}), {}", if pressed.clicked { "taken" } else { "nothing under it" })); // i18n: not shown (a log's line)
            return pressed.clicked;
        }
        let found = self.panels.all().enumerate().find_map(|(i, p)| {
            p.items.iter().find(|item| format!("{:?}", item.action) == name).map(|item| (i, p.zone, item.rect.center()))
        });
        let Some((panel, zone, at)) = found else {
            let shown: Vec<String> = self.panels.all().flat_map(|p| p.items.iter().map(move |item| format!("{:?}:{:?}", p.zone, item.action))).collect();
            crate::overlay::vr_log::line(&format!("sandbox press: {name} is not shown; shown: {}", shown.join(" "))); // i18n: not shown (a log's line)
            return false;
        };
        self.panels.hover(Some((panel, at)));
        let pressed = self.panels.press(snap);
        self.panels.release();
        crate::overlay::vr_log::line(&format!("sandbox press: {name} on {zone:?} at ({:.0}, {:.0}), {}", at.x, at.y, if pressed.clicked { "taken" } else { "nothing under it" })); // i18n: not shown (a log's line)
        pressed.clicked
    }

    /// Called for tracking-space resets and device-role changes, including while the camera is closed.
    pub fn player_following(&self) -> bool {
        self.hand.open()
    }

    pub fn player_motion(&mut self, now: Instant, tracking: Matrix34) {
        self.hand.anchor.advance(now, tracking);
    }

    pub fn invalidate_camera_tracking(&mut self) {
        self.hand.anchor.recenter(Instant::now());
        self.camera_reopen.invalidate();
        self.camera_follow.clear();
        self.camera_exclusion.clear();
        self.camera_heads.clear();
        self.camera_seen=None;
        self.camera_looks=0;
        self.camera_measured_width=None;
        self.camera_stereo_at=None;
        self.camera_panel_seen_ns=None;
        self.camera_epoch=Instant::now();
    }

    pub(super) fn camera_scale_measured(&self) -> bool {
        self.camera_measured_width.is_some()
    }
    pub(super) fn camera_stereo_recent(&self) -> bool {
        self.camera_stereo_at.is_some_and(|at|at.elapsed()<Duration::from_secs(2))
    }
    /// The menus' state for a menu mismatch report ([`crate::mismatch`]): what the buttons take as open and why, the press under way, what
    /// of ours shows.
    /// What of ours shows around VRChat's menus, as the person saw it: the layout a "Wrong menu showing" report is about.
    pub(super) fn layout_shown(&self) -> String {
        match self.panels.open_menu() {
            Some(menu) if self.last_shown => format!("{menu:?} on {:?}{}", self.buttons.open(), if self.panels.sheet_open() { ", a page up" } else { "" }), // i18n: not shown (a menu mismatch report's line)
            _ => "nothing".into(), // i18n: not shown (a menu mismatch report's line)
        }
    }

    /// A feedback button of the menu mismatch strip was pressed (batch 1130 L): after its report is taken, it helps at once. "Menu should be off" puts
    /// away everything of ours around VRChat's menus (the parts, a page, the camera's tools) and takes VRChat's state anew ([`MenuButtons::person_said_off`]);
    /// "Wrong menu showing" shows the other of the two menus' parts ([`MenuButtons::person_said_wrong`]). N4N0's own menu, when it is up, is what either
    /// button means, and goes with its page ([`own_menu_said_off`]). The others only report. Says what it did, for the log.
    pub fn feedback(&mut self, kind: crate::mismatch::Kind, snap: &Snapshot) -> String {
        use crate::mismatch::Kind;
        let was = self.buttons.open();
        // Held still by no camera while the person says the Quick Menu's parts do not belong here: that is VRChat's Main Menu, on a page its log does not name.
        if snap.vrchat.world.held_still.still && !self.standalone.is_open() && matches!(kind, Kind::MenuShouldBeOff | Kind::WrongMenu) && matches!(was, Open::QuickMenu(_)) {
            self.buttons.held_still_by_word();
        }
        let main_menu_up = snap.vrchat.world.main_menu.up() || self.buttons.held_for_menu();
        // Its page too, or it would go on over VRChat's Quick Menu when that is up.
        if own_menu_said_off(kind, &mut self.standalone) {
            (self.standalone_ask, self.standalone_page) = (None, None);
            self.panels.close_sheet();
            if kind == Kind::WrongMenu {
                return format!("wrong menu showing: N4N0's own menu closed, {was:?} as it was"); // i18n: not shown (a log's line)
            }
        }
        match kind {
            Kind::MenuShouldBeOff => {
                if self.panels.camera_tools_up() {
                    self.camera_said_off = Some(snap.camera_open_said);
                }
                self.buttons.person_said_off(main_menu_up);
                self.qm_check.stop();
                // The parts, a page with them, go at the next turn, all at once (`Panels::set_open` with nothing open, then `close`).
                format!("menu should be off: {was:?} -> Closed, VRChat's Main Menu taken as {}", if main_menu_up { "up" } else { "closed" }) // i18n: not shown (a log's line)
            }
            Kind::WrongMenu => {
                let now = self.buttons.person_said_wrong(main_menu_up);
                self.qm_check.stop();
                format!("wrong menu showing: {was:?} -> {now:?}") // i18n: not shown (a log's line)
            }
            Kind::WheelShouldBeOn | Kind::QuickMenuShouldBeOn => format!("{kind:?}: reported only"), // i18n: not shown (a log's line)
        }
    }

    pub fn mismatch_state(&self) -> Vec<(String, String)> {
        vec![
            ("taken as open".into(), format!("{:?}", self.buttons.open())), // i18n: not shown (a menu mismatch report's line)
            ("why".into(), self.buttons.why().into()),
            ("presses under way [left, right] (ms held, what VRChat had up, a double tap's second, opened a wheel, unseen)".into(), format!("{:?}", self.buttons.presses.map(|p| p.map(|p| (p.began.elapsed().as_millis(), p.found, p.second_tap, p.used, p.unseen))))), // i18n: not shown (a menu mismatch report's line)
            ("wheels taken as open [left, right]".into(), format!("{:?}", self.buttons.wheels())), // i18n: not shown (a menu mismatch report's line)
            ("Main Menu taken as up".into(), self.buttons.main_menu().to_string()), // i18n: not shown (a menu mismatch report's line)
            ("last hand".into(), format!("{:?}", self.buttons.last)), // i18n: not shown (a menu mismatch report's line)
            ("ours".into(), self.doing()),
            ("layout shown (ours)".into(), self.layout_shown()), // i18n: not shown (a menu mismatch report's line)
            ("Quick Menu check".into(), format!("{:?}", self.qm_check.why())), // i18n: not shown (a menu mismatch report's line)
        ]
    }

    /// What is up, for a note in the log when a turn took too long.
    pub fn doing(&self) -> String {
        format!("open {:?}, {}", self.panels.open_menu(), self.panels.doing()) // i18n: not shown (a note in the log)
    }

    /// Why the tiles around VRChat's camera cannot show, for its switch in Settings.
    pub(super) fn camera_note(&self, snap: &Snapshot) -> Option<String> {
        let settings = &snap.settings;
        if !settings.orbit.camera_tiles || !snap.steamvr.running {
            return None;
        }
        if !settings.osc.enabled {
            return Some(orbiters_i18n::mark("OSC is off in these settings, so Orbiters cannot tell that the camera is open.").to_string());
        }
        if snap.vrchat.running && snap.camera_open_said.is_none() {
            return Some(orbiters_i18n::mark("VRChat does not say whether its camera is open: turn on OSC in its Action Menu.").to_string());
        }
        self.camera_watch.as_ref().and_then(|watch| watch.problem()).map(str::to_string)
    }

    /// Where VRChat's camera panel is now by VRChat's own rules (`camera_reckon`), with no picture read: laid by the left hand when it opens,
    /// carried by the hand that grips it, gone when a trigger presses its X. `sandbox`: each new sighting of the picture reader is written
    /// beside it to `camera-truth.jsonl`, the error of this prototype measured.
    pub(super) fn camera_reckon_turn(&mut self, steamvr: &vr::Client, actions: &Actions, input_read: bool, prediction: f32, vsync: Option<Instant>, clock2: bool, wanted: bool, sandbox: bool, avatar: Option<&str>) -> Option<Plane> {
        use crate::overlay::orbit::camera_reckon::PANEL_WIDTH_M;
        if !wanted {
            // The camera's tools gone (its close among them): nothing is measured or kept, and the marks are no longer asked for (Astra
            // 2026-12-06: a close while keeping left the marks asked for).
            if self.camera_keeping || self.camera_reposition.is_measuring() {
                self.camera_keeping = false;
                self.camera_keeper.clear();
                self.camera_reposition.cancel();
                self.retire_looker();
            }
            self.camera_paused = false;
            if crate::calcheck::on() {
                crate::calcheck::placed(crate::calcheck::Element::CameraTools, 0, crate::calcheck::CodePath::Hidden, crate::calcheck::Hidden::NotOpen, None, 0.0);
                crate::calcheck::set_plane(None);
            }
            return None;
        }
        // The hands where they are when this picture lights the headset's displays, as VRChat's own frame has them (SteamVR's poses for a
        // frame are predicted to that moment): to the next vsync and from it to the photons. Without the second part every grab and let-go
        // of a moving hand was laid where the hand had been that much earlier than where VRChat laid it (Virtual Desktop's controllers give
        // SteamVR their speed; the sandbox's do not, nor a vsync-to-photons time).
        let photons = steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| s.is_finite()).unwrap_or(0.0).clamp(0.0, 0.05);
        let to_vsync = prediction;
        let prediction = (prediction + photons).min(0.1);
        let mut poses = [Pose::default(); MAX_DEVICES];
        steamvr.predicted_poses(Universe::Standing, prediction, &mut poses);
        let polled = Instant::now();
        let sampled = crate::flight::now();
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| steamvr.controller_index(role));
        let tracked = |d: u32| poses.get(d as usize).filter(|p| p.pose_is_valid);
        let hands = devices.map(|d| d.and_then(tracked).map(|p| p.device_to_absolute));
        let head = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute);
        // VRChat's frame clock while the camera is open, nothing of it while it is closed. Off (the default, Settings › Calibration's
        // "Follow VRChat's frame timing"): nightly.22's own clock and placing, unchanged; the shared clock is fed from the same record
        // only while a calibration check records (no call of its own). On (batch 1227 frame-clock2): the shared clock reads the newest
        // compositor record each turn and keeps this poll of the hands and the head to redo VRChat's poses from.
        let carry = super::held_twin::Carry::chosen();
        self.camera_clock2 = clock2;
        if carry != super::held_twin::Carry::Turn {
            let for_at = polled + Duration::from_secs_f32(prediction.max(0.0));
            let kept = || [devices[0].and_then(|d| poses.get(d as usize)), devices[1].and_then(|d| poses.get(d as usize)), Some(&poses[0])].map(|p| p.and_then(super::held_twin::Sampled::of));
            if clock2 {
                super::frame_clock::turn(steamvr, polled, for_at, kept(), vsync, photons);
            } else {
                let seen = self.camera_twin_turn(steamvr, polled);
                if crate::calcheck::on() {
                    super::frame_clock::turn_seen(polled, for_at, kept(), vsync, photons, seen);
                }
            }
        }
        if !self.camera_reckon.opened() {
            // A new opening: what the last one's pictures told of the panel (its width, its way up) is not known of this one.
            self.camera_reposition.forget();
            // VRChat's grab as the binding VRChat uses clicks it, read anew at each opening (a binding changed in SteamVR's settings counts).
            let controller = [ControllerRole::RightHand, ControllerRole::LeftHand].into_iter().find_map(|role| steamvr.controller_index(role).and_then(|d| steamvr.string_property(d, vr::prop::CONTROLLER_TYPE)));
            let url = controller.as_ref().and_then(|c| std::ffi::CString::new(format!("{c}_250820_CurrentURL_steamvrinput")).ok()).and_then(|key| steamvr.setting_string(crate::overlay::orbit::vrchat_grip::VRCHAT_APP_KEY, &key));
            let (clicks, from) = crate::overlay::orbit::vrchat_grip::vrchat_grab(url.as_deref(), vr::runtime_dir().as_deref(), controller.as_deref().unwrap_or(""));
            if self.camera_grab_clicks != Some(clicks) {
                crate::overlay::vr_log::line(&format!("camera reckon: VRChat's grab on {controller:?} from {from}: {clicks:?}, predicted {:.1} ms ahead ({:.1} of them vsync to photons)", prediction * 1000.0, photons * 1000.0)); // i18n: not shown (diagnostics)
            }
            self.camera_grab_clicks = Some(clicks);
            if let (Some(head), Some(left)) = (head, hands[0]) {
                use crate::overlay::orbit::camera_reckon::{Fit, FitFrom, Fits};
                let wrist = crate::overlay::orbit::camera_reckon::left_wrist(Duration::from_millis(500));
                // Read at each opening: what was lined up or measured for the avatar worn, else the guess (the sandbox's in the sandbox, a
                // headset's measured on Enzo's pictures elsewhere); never another avatar's measure (batch 1207).
                let fits = Fits::load();
                self.tools_drag.opened(avatar, &fits);
                let found = fits.for_avatar_at(avatar, self.camera_eye);
                let fit = found.map_or(guess_fit(sandbox), |(fit, _)| fit);
                let own = found.is_some_and(|(_, from)| from != FitFrom::Latest) && wrist.is_some();
                let panel = self.camera_reckon.open_fitted(&head, &left, wrist.as_ref(), &fit);
                let by_person = own && found.is_some_and(|(_, from)| from == FitFrom::Person);
                // Batch 1227 D round 2: what VRChat's poses said of the copy with this lining up before, to learn its world with.
                self.camera_resync.know_offset(fit.osc_offset_m.filter(|_| by_person));
                // N4N0's marks on the avatar worn, and the eyes' pictures readable: the opening is read by them (batch 1213).
                let awaiting_marks = self.camera_worn_marks && !self.tune.camera_use_window && steamvr.compositor().is_ok();
                // Without them the panel itself is looked for in the eyes' pictures, before the tools show (batch 1235). What the person lined up
                // stays theirs.
                self.retire_spotter();
                let awaiting_spot = !awaiting_marks && !by_person && !self.tune.camera_use_window && self.start_spotter(steamvr, panel, &head, &fit);
                self.camera_measuring = Measuring { opened: Some(Instant::now()), wrist, head: Some(head), kept: own, by_person, avatar: avatar.map(str::to_string), awaiting_marks, awaiting_spot, ..Default::default() };
                let how = match found.map(|(_, from)| from) {
                    Some(FitFrom::Person) => "by the person's lining up for this avatar", // i18n: not shown (diagnostics)
                    Some(FitFrom::Picture) => "by the picture's measure for this avatar", // i18n: not shown (diagnostics)
                    Some(FitFrom::Latest) => "by the latest measure (another avatar), to be measured by the picture", // i18n: not shown (diagnostics)
                    None => "by the guess, to be measured by the picture", // i18n: not shown (diagnostics)
                };
                crate::overlay::vr_log::line(&format!("camera reckon: opened by the left hand ({}), {how} {fit:?}, panel {panel:?}{}", if wrist.is_some() { "VRChat's wrist" } else { "controller" }, if awaiting_marks { ", N4N0's marks read before the tools show" } else if awaiting_spot { ", VRChat's panel looked for in the picture before the tools show" } else { "" })); // i18n: not shown (diagnostics)
                self.camera_session.event(Instant::now(), if by_person { "opened_lined_up" } else if wrist.is_some() { "opened_wrist" } else { "opened_controller" }, None, None); // i18n: not shown (a record's field)
            }
        }
        // The marks readable now: the eyes' pictures can be read and VRChat says the avatar worn has them.
        let marks_readable = self.camera_worn_marks && !self.tune.camera_use_window && steamvr.compositor().is_ok();
        if std::mem::take(&mut self.camera_paused) && self.camera_reckon.opened() {
            // Back from a pause with the camera still open (CT1): the panel is read again as at an opening.
            self.camera_measuring = self.camera_measuring.resumed(Instant::now(), marks_readable);
            crate::overlay::vr_log::line(&format!("camera reckon: the overlay is back with the camera open{}", if marks_readable { ", N4N0's marks read again before the tools show" } else { "" })); // i18n: not shown (diagnostics)
        } else if marks_readable && self.camera_measuring.marks_answered_late(Instant::now()) {
            // VRChat said the avatar has the marks only after the opening (CT3).
            crate::overlay::vr_log::line("camera reckon: VRChat said after the opening that the avatar worn has N4N0's marks: the rest of the opening is read by them"); // i18n: not shown (diagnostics)
        }
        let held = self.camera_reckon.held_hand();
        // Unknown input is not a release: the holding hand keeps it.
        let clicks = if input_read { actions.grab_states(steamvr) } else { [None; 2] };
        let clicked = std::array::from_fn(|i| clicks[i].unwrap_or(held == Some(i)));
        // Pulled as far as VRChat's own grab needs (`vrchat_grip`); our click where SteamVR gives no pull or VRChat's grab is not one.
        let pulls = if input_read { actions.grip_pulls(steamvr) } else { [None; 2] };
        let grips = self.camera_grips.step(pulls, self.camera_grab_clicks.unwrap_or([None; 2]), clicked);
        // A grip our "Grab to drag" took never reaches VRChat: it takes no camera there.
        let grips: [bool; 2] = std::array::from_fn(|h| grips[h] && (held == Some(h) || !self.tools_grip[h]));
        // A press is taken with the hand as the VRChat frame that read it had it, not at our poll (batch 1227 B): at 200 deg/s one poll
        // is 3-6 degrees, kept in the grip for the whole carry.
        let changed = if input_read && carry != super::held_twin::Carry::Turn { actions.grab_changed_s(steamvr) } else { [None; 2] };
        self.camera_reckon.take_hands = self.camera_take_hands(steamvr, polled, devices, pulls, changed, grips);
        // Carried at once when VRChat's own reach rule gives it the panel; only N4N0's marks seeing it stay behind undo that (no pin, no
        // timeout rollback: batch 1227 B).
        self.camera_reckon.optimistic = carry != super::held_twin::Carry::Turn;
        let samples = if input_read { actions.camera_trigger_samples(steamvr) } else { [None; 2] };
        let triggers = std::array::from_fn(|h| self.camera_triggers[h].scene_press(samples[h]));
        self.camera_measure();
        self.camera_spot_turn();
        let now = Instant::now();
        let viewer = head.as_ref().map(space::position);
        // Whether a grip is verified by the marks before the tools follow it: from the camera, the setting and whether the eyes can be read, never from
        // whether the tools show now (CT2: a grip before the first showing, or with the wheel up, took the camera by nearness alone and the tools
        // followed an empty hand). The keeper's reading is offered alike, so that a real pickup is proven then too.
        self.camera_keep_offered = wanted && !self.camera_lining && !self.tune.camera_use_window && steamvr.compositor().is_ok();
        let (frame, happened) = if grips_verified(self.camera_grab_reposition && !self.shutter.quiet(), self.camera_worn_marks_said, self.camera_keep_offered, self.camera_lining) {
            // Only lining up by hand owns the grips. A menu or a panel of ours under the hand no longer consumes a grip (b1209: rel5's three
            // real 275 mm pickups had no take): a grip moves nothing before VRChat's camera is seen going with the hand, so it needs no mask.
            let occupied = [self.camera_lining; 2];
            if held.is_some_and(|h| occupied[h] && grips[h]) {
                self.camera_grab_window = Default::default();
            }
            self.camera_reckon.camera_step(now, hands, grips, triggers, viewer, occupied)
        } else {
            if self.camera_reckon.marks_control {
                if self.shutter.quiet() && !self.camera_lining {
                    self.camera_reckon.follow_through_shutter(grips);
                } else {
                    self.camera_reckon.end_verification();
                }
            }
            self.camera_reckon.step_viewed_at(now, hands, grips, triggers, viewer)
        };
        if let Some((before, after)) = self.camera_reckon.rollback_from.take().zip(frame) {
            crate::overlay::vr_log::line(&format!("camera reckon: unconfirmed carry timed out or rolled back to anchor (carry_probes {}, kept {}, not {}, last_why {:?})", self.camera_keeper.carry_probe_count(), self.camera_keep_tally.0, self.camera_keep_tally.1, self.camera_keep_tally.2)); // i18n: not shown (diagnostics)
            self.camera_reposition_ease = Some((now, crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&after), &before), Duration::from_millis(120)));
        }
        // A pickup just proven: the tools glide from where they waited onto the carrying hand, never jump (b1209).
        if let Some((before, after)) = self.camera_reckon.glide_from.take().zip(frame) {
            self.camera_reposition_ease = Some((now, crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&after), &before), crate::overlay::orbit::camera_reposition::GRAB_GLIDE));
        }
        let stepped = frame;
        let frame = if self.camera_lining { frame } else { self.camera_resync_turn(frame, hands, grips, &happened, prediction) };
        let resynced = frame;
        let frame = self.camera_reposition_turn(steamvr, head, hands, grips, frame, sandbox, prediction);
        // Held: put in the hand as VRChat's shown frame has it, and (by default) carried by that controller (batch 1227 B).
        // Each hand's speed for the recorder: from its moves over at least 15 ms (the sandbox's driver gives SteamVR no velocity).
        if crate::calcheck::on() {
            let at = hands.map(|m| m.map(|m| [m.m[0][3], m.m[1][3], m.m[2][3]]));
            match self.camera_speed_from {
                Some((was, from)) if polled.saturating_duration_since(was) >= Duration::from_millis(15) => {
                    let dt = polled.saturating_duration_since(was).as_secs_f32();
                    self.camera_hand_speed = std::array::from_fn(|i| match (from[i], at[i]) {
                        (Some(a), Some(b)) => ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() / dt,
                        _ => 0.0,
                    });
                    self.camera_speed_from = Some((polled, at));
                }
                Some(_) => {}
                None => self.camera_speed_from = Some((polled, at)),
            }
        }
        let frame = if clock2 {
            self.camera_held_clock2(frame, hands, devices, to_vsync, carry)
        } else {
            let placed = self.camera_held_twin(steamvr, frame, hands, devices, to_vsync, carry);
            if crate::calcheck::on() {
                self.camera_record_today(hands, to_vsync, carry);
            }
            placed
        };
        if crate::flight::on() {
            use crate::flight::{self, Device, Rec, Turn};
            let device = |p: &Pose| Device { pose: p.device_to_absolute, velocity: p.velocity, angular: p.angular_velocity };
            flight::push(Rec::Turn(Turn {
                t: sampled, prediction_s: prediction, head: tracked(0).map(device),
                hands: devices.map(|d| d.and_then(tracked).map(device)), devices,
                grips: clicks, pulls, triggers, sticks: None,
            }));
            for (name, hand) in [("taken", happened.taken), ("let_go", happened.let_go), ("ignored", happened.ignored), ("passed_from", happened.passed_from), ("pressed", happened.pressed.map(|p| p.0))] {
                if hand.is_some() { flight::event(name, hand, None, None); }
            }
            if happened.closed { flight::event("closed", None, None, None); } // i18n: not shown (flight recorder)
        }
        if self.camera_session.on() {
            let now = Instant::now();
            let h = &happened;
            // i18n: not shown (a record's fields)
            for (what, hand) in [("taken", h.taken), ("let_go", h.let_go), ("ignored", h.ignored), ("passed_from", h.passed_from), ("pressed", h.pressed.map(|p| p.0))] {
                if hand.is_some() {
                    self.camera_session.event(now, what, None, hand);
                }
            }
            if h.closed {
                self.camera_session.event(now, "closed", None, None); // i18n: not shown (a record's field)
            }
            self.camera_session.turn(now, head, hands, grips, pulls, triggers, stepped, frame, prediction);
        }
        if happened != Default::default() {
            crate::overlay::vr_log::line(&format!("camera reckon: {happened:?}, grips {grips:?}, pulls {pulls:?}, triggers {triggers:?}, predicted {:.1} ms", prediction * 1000.0)); // i18n: not shown (diagnostics)
            if sandbox {
                // When each take and let-go was seen, against the sandbox's commanded input times (same clock: QueryPerformanceCounter).
                let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "prediction_s": prediction, "taken": happened.taken, "let_go": happened.let_go, "ignored": happened.ignored, "passed_from": happened.passed_from, "grips": grips, "pulls": pulls, "hands": hands.map(|h| h.map(|h| h.m)), "panel": frame.map(|f| f.m) });
                if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-events.jsonl")) {
                    use std::io::Write;
                    let _ = writeln!(file, "{line}");
                }
            }
        }
        if sandbox {
            if let (Some((at, seen)), Some(now)) = (self.camera_sighting, frame) {
                if self.camera_reckon_logged.due(Duration::from_millis(200)) {
                    let apart = (0..3).map(|i| (seen.m[i][3] - now.m[i][3]).powi(2)).sum::<f32>().sqrt();
                    let trace: f32 = (0..3).map(|c| (0..3).map(|i| seen.m[i][c] * now.m[i][c]).sum::<f32>()).sum();
                    let turned = ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees();
                    let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "sighting_age_ms": at.elapsed().as_secs_f32() * 1000.0, "error_mm": apart * 1000.0, "error_deg": turned, "held": self.camera_reckon.held_hand(), "reckon": now.m, "sighting": seen.m, "hands": hands.map(|h| h.map(|h| h.m)), "head": head.map(|h| h.m) });
                    let path = orbiters_core::paths::logs_dir().join("camera-truth.jsonl");
                    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                        use std::io::Write;
                        let _ = writeln!(file, "{line}");
                    }
                }
            }
        }
        // A missing frame short-circuits the watch check as it did before.
        let shown = frame.filter(|_| {
            let unreadable = self.camera_watch.as_ref().is_some_and(|watch| watch.problem().is_some());
            self.camera_measuring.shown(self.camera_reckon.taken_since_open(), unreadable)
        });
        if shown.is_some() && !self.camera_measuring.shown_once {
            self.camera_measuring.shown_once = true;
            if let Some(opened) = self.camera_measuring.opened.filter(|_| self.camera_measuring.awaiting_marks) {
                let how = match self.camera_measuring.placed_by {
                    Some(PlacedBy::Marks) => "placed by N4N0's marks", // i18n: not shown (diagnostics)
                    Some(PlacedBy::Outline) => "no reading of the marks yet: where VRChat's outline put it", // i18n: not shown (diagnostics)
                    None => "no reading of the marks yet: at the fit's place", // i18n: not shown (diagnostics)
                };
                crate::overlay::vr_log::line(&format!("camera reckon: the tools show {} ms after the opening, {how}", opened.elapsed().as_millis())); // i18n: not shown (diagnostics)
            }
        }
        if crate::flight::on() {
            crate::flight::push(crate::flight::Rec::Camera(crate::flight::Camera {
                t: crate::flight::now(), hands, grips, held: self.camera_reckon.held_hand().map(|h| h as u8),
                copy: stepped, shown, unit: self.camera_reckon.unit(),
                right_side: self.camera_side == camera_track::Side::Right, clearance: self.camera_clearance,
            }));
        }
        if crate::calcheck::on() {
            let unreadable = self.camera_watch.as_ref().is_some_and(|watch| watch.problem().is_some());
            self.calcheck_camera(frame, stepped, resynced, shown, unreadable);
        }
        let frame = shown?;
        let unit = self.camera_reckon.unit();
        self.camera_panel_seen_ns = Some(orbiters_core::clock::now_ns());
        self.camera_looks = self.camera_looks.max(CAMERA_LOOKS_TO_SHOW);
        self.camera_measured_width = Some(unit * camera_track::PANEL_SIZE[0]);
        let _ = PANEL_WIDTH_M;
        // The camera's translations are drawn over the panel placed here too (batch 1207: only the eye-picture path published it, so with the
        // default reckoning, Enzo's, no translation ever showed on the camera: "camera labels: hidden: no fresh camera panel pose").
        publish_camera_panel(&frame, unit);
        Some(Plane { frame, unit })
    }

    /// One turn of VRChat's frame clock ([`super::held_twin::FrameTwin`]): the newest frame's record, and at most every
    /// [`super::held_twin::LEARN_EVERY`] a head fit (about 45 asks of SteamVR's history): nightly.22's clock, used while "Follow VRChat's
    /// frame timing" is off. The record read, for the shared clock while a calibration check records.
    fn camera_twin_turn(&mut self, steamvr: &vr::Client, polled: Instant) -> Option<super::held_twin::FrameSeen> {
        use super::held_twin::{FrameSeen, Fitted};
        let Ok(compositor) = steamvr.compositor() else { return None };
        let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
        if compositor.frame_timings(&mut timings) != 1 {
            return None;
        }
        let Some(seen) = FrameSeen::from_timing(&timings[0]) else { return None };
        // The vsync before the read: the frame recorded is shown from it at the latest.
        let vsync = steamvr.time_since_vsync().filter(|s| s.is_finite() && (0.0..0.1).contains(s)).and_then(|s| polled.checked_sub(Duration::from_secs_f32(s))).unwrap_or(polled);
        self.camera_twin.observe(polled, vsync, seen);
        let now = Instant::now();
        let mut history = |s: f32| {
            let mut past = [Pose::default(); MAX_DEVICES];
            steamvr.predicted_poses(Universe::Standing, s, &mut past);
            past[0].pose_is_valid.then_some(past[0].device_to_absolute)
        };
        if let Some(fitted) = self.camera_twin.learn(now, &mut history) {
            if matches!(fitted, Fitted::Learnt { .. }) && self.camera_twin_logged.due(Duration::from_secs(2)) {
                crate::overlay::vr_log::line(&format!("held twin: VRChat's frame every {:.1} ms ({} presents{}), its poses for {:?} ms after a frame's time (median), last fit {fitted:?}, fits kept {} of {}, next frame foreseen right {:.0}% by spacings, {:.0}% by beat, {:.0}% by the middle spacing (using {:?})", self.camera_twin.interval().unwrap_or(0.0) * 1000.0, seen.presents, if seen.reprojection & super::held_twin::MOTION_SMOOTHED != 0 { ", SteamVR motion smoothing" } else { "" }, self.camera_twin.anchored().map(|(a, l)| (a, l * 1000.0)), self.camera_twin.fits.1, self.camera_twin.fits.0, self.camera_twin.scores[0] * 100.0, self.camera_twin.scores[1] * 100.0, self.camera_twin.scores[2] * 100.0, self.camera_twin.using())); // i18n: not shown (diagnostics)
            }
        }
        Some(seen)
    }

    /// Each hand's pose at the render moment of the VRChat frame that read its grip's press, for a press this turn (None otherwise, or
    /// while VRChat's clock is unknown). The press is dated where the pull crossed VRChat's take between our two polls, else by SteamVR's
    /// `fUpdateTime` of our grab click, else at our poll.
    fn camera_take_hands(&mut self, steamvr: &vr::Client, polled: Instant, devices: [Option<u32>; 2], pulls: [Option<f32>; 2], changed: [Option<f32>; 2], grips: [bool; 2]) -> [Option<Matrix34>; 2] {
        let was = std::mem::replace(&mut self.camera_grips_was, grips);
        let before = self.camera_pulls_was.replace((polled, pulls));
        if !(if self.camera_clock2 { super::frame_clock::ready() } else { self.camera_twin.ready() }) {
            return [None; 2];
        }
        let clicks = self.camera_grab_clicks.unwrap_or([None; 2]);
        std::array::from_fn(|h| {
            if !grips[h] || was[h] {
                return None;
            }
            let crossed = before.and_then(|(at, p)| {
                let (p0, p1, take) = (p[h]?, pulls[h]?, clicks[h]?.take);
                (p1 > p0 && p0 < take).then(|| at + polled.saturating_duration_since(at).mul_f32(((take - p0) / (p1 - p0)).clamp(0.0, 1.0)))
            });
            let edge = crossed.or_else(|| changed[h].and_then(|s| polled.checked_sub(Duration::from_secs_f32(-s)))).unwrap_or(polled);
            let read_in = if self.camera_clock2 { super::frame_clock::with(|twin| twin.first_frame_after(edge)) } else { self.camera_twin.first_frame_after(edge) }?;
            let mut poses = [Pose::default(); MAX_DEVICES];
            steamvr.predicted_poses(Universe::Standing, signed_s(read_in, Instant::now()), &mut poses);
            let pose = devices[h].and_then(|d| poses.get(d as usize)).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
            crate::overlay::vr_log::line(&format!("held twin: {} grip pressed {:.1} ms before our poll ({}), taken in VRChat's frame for {:.1} ms from it", if h == 0 { "left" } else { "right" }, polled.saturating_duration_since(edge).as_secs_f32() * 1000.0, if crossed.is_some() { "pull crossed VRChat's take" } else if changed[h].is_some() { "SteamVR's update time" } else { "our poll" }, signed_s(read_in, polled) * 1000.0)); // i18n: not shown (diagnostics)
            pose
        })
    }

    /// nightly.22's placing, unchanged, while "Follow VRChat's frame timing" is off (the default).
    /// The held camera's panel as VRChat's shown frame has it: the hands sampled once per VRChat frame, at its render moment
    /// ([`super::held_twin::FrameTwin::shown`]), and what was done to the panel in the hand kept. With [`super::held_twin::Carry::Device`]
    /// its tools are told relative to the holding controller ([`Self::camera_carrier`]). Lying, unchanged.
    fn camera_held_twin(&mut self, steamvr: &vr::Client, frame: Option<Matrix34>, hands: [Option<Matrix34>; 2], devices: [Option<u32>; 2], to_vsync: f32, carry: super::held_twin::Carry) -> Option<Matrix34> {
        use super::held_twin::{Carry, HeldPath};
        let held = self.camera_reckon.held_hand().filter(|_| carry != Carry::Turn);
        let path = match (held, frame) {
            (Some(h), Some(f)) => {
                let sample = |at: Instant| {
                    let mut poses = [Pose::default(); MAX_DEVICES];
                    steamvr.predicted_poses(Universe::Standing, signed_s(at, Instant::now()), &mut poses);
                    devices.map(|d| d.and_then(|d| poses.get(d as usize)).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute))
                };
                // The frame VRChat is drawing: its hands sampled now, as near its own read as our turn comes.
                let now = Instant::now();
                if let Some(at) = self.camera_twin.drawing(now) {
                    self.camera_twin.hands_for(at, || sample(at));
                }
                match (hands[h], devices[h], self.camera_twin.shown(now, to_vsync)) {
                (Some(hand_now), Some(device), Some(shown)) => {
                    let twin = self.camera_twin.hands_for(shown.render, || sample(shown.render));
                    // VRChat's next frame as likely up as its recent frame times say: the hands weighed between the two.
                    let next = shown.next.map(|(at, w)| (self.camera_twin.hands_for(at, || sample(at)), w));
                    let twin = match next {
                        Some((hands, w)) => std::array::from_fn(|i| match (twin[i], hands[i]) {
                            (Some(a), Some(b)) => Some(super::held_twin::blend(&a, &b, w)),
                            (a, _) => a,
                        }),
                        None => twin,
                    };
                    // SteamVR's motion smoothing carries VRChat's last two frames' motion on between them: the panel moves on there.
                    let twin = match self.camera_twin.smoothing(now, to_vsync).and_then(|(before, w)| self.camera_twin.held_for(before).map(|b| (b, w))) {
                        Some((before, w)) => std::array::from_fn(|i| match (before[i], twin[i]) {
                            (Some(a), Some(b)) => Some(super::held_twin::extrapolate(&a, &b, w)),
                            (_, b) => b,
                        }),
                        None => twin,
                    };
                    match twin[h] {
                        Some(hand_then) => {
                            let placed = super::held_twin::retimed(&f, &hand_now, &hand_then);
                            self.camera_carrier = (carry == Carry::Device).then_some((device, hand_now));
                            let path = if carry == Carry::Device { HeldPath::Device } else { HeldPath::Frame };
                            self.camera_note_path(path);
                            return Some(placed);
                        }
                        None => HeldPath::TurnPrediction,
                    }
                }
                _ => HeldPath::TurnPrediction,
            }
            }
            _ => HeldPath::Lying,
        };
        if path == HeldPath::Lying {
            self.camera_twin.release();
        }
        self.camera_carrier = None;
        self.camera_note_path(path);
        frame
    }

    /// The held camera's panel as VRChat's shown frame has it (batch 1227 frame-clock2): the frame on screen on the vsync our picture
    /// lands on, as the shared frame clock reads it ([`super::frame_clock::read`]: a frame, two weighed by the chance of the next, or
    /// SteamVR's motion smoothing carrying the newest frame's motion on), its hands redone from our own polls about the moment VRChat
    /// read them ([`super::frame_clock::hands_at`]), and what was done to the panel in the hand kept. The way over from and back to our
    /// turn's prediction is eased ([`super::held_twin::Ease`]). With [`super::held_twin::Carry::Device`] its tools are told relative to
    /// the holding controller ([`Self::camera_carrier`]). Lying, unchanged.
    fn camera_held_clock2(&mut self, frame: Option<Matrix34>, hands: [Option<Matrix34>; 2], devices: [Option<u32>; 2], to_vsync: f32, carry: super::held_twin::Carry) -> Option<Matrix34> {
        use super::held_twin::{Carry, HeldPath, OnScreen};
        let now = Instant::now();
        let dt = self.camera_ease_at.replace(now).map_or(0.0, |was| now.saturating_duration_since(was).as_secs_f32()).min(0.1);
        let held = self.camera_reckon.held_hand().filter(|_| carry != Carry::Turn);
        let (Some(h), Some(f)) = (held, frame) else {
            self.camera_ease.reset();
            super::frame_clock::release();
            self.camera_carrier = None;
            self.camera_note_path(HeldPath::Lying);
            return frame;
        };
        // The hands the screen shows: one moment, or two weighed (a blend, or the carry of SteamVR's motion smoothing).
        let reading = super::frame_clock::read(now, to_vsync);
        let then = reading.and_then(|r| {
            let at = |t: Instant| super::frame_clock::hands_at(t).and_then(|hands| hands[h]);
            match r.on_screen {
                OnScreen::Frame(a) => at(a),
                OnScreen::Blend(a, b, w) => Some(super::held_twin::blend(&at(a)?, &at(b)?, w)),
                OnScreen::CarriedOn(a, b, w) => Some(super::held_twin::extrapolate(&at(a)?, &at(b)?, w)),
            }
        });
        let correction = hands[h].zip(then).map(|(now_hand, then_hand)| super::held_twin::correction(&now_hand, &then_hand));
        let applied = self.camera_ease.step(correction, dt);
        if crate::calcheck::on() {
            use crate::calcheck::Placement;
            let placement = if applied.is_some() && self.camera_ease.weight >= 0.5 { Placement::FrameClock } else { Placement::FrameClockWaiting };
            let (reshown, fps) = super::frame_clock::recorder_facts();
            crate::calcheck::held(placement, reading.map(|r| r.lag_s), reshown, fps, self.camera_hand_speed[h], self.camera_ease.weight, super::frame_clock::head_off_mm());
        }
        match (hands[h], devices[h], applied) {
            (Some(hand_now), Some(device), Some(c)) => {
                let placed = super::held_twin::corrected(&f, &hand_now, &c);
                self.camera_carrier = (carry == Carry::Device).then_some((device, hand_now));
                self.camera_note_path(if carry == Carry::Device { HeldPath::Device } else { HeldPath::Frame });
                Some(placed)
            }
            _ => {
                self.camera_carrier = None;
                self.camera_note_path(HeldPath::TurnPrediction);
                frame
            }
        }
    }

    /// The recorder's line for a turn placed by nightly.22's own clock ([`Self::camera_held_twin`], the switch off): the same facts as
    /// frame clock 2's turns, read from the shared clock fed from nightly.22's record ([`super::frame_clock::turn_seen`]), so one
    /// recording with the switch off and one with it on compare. Nothing here changes the placing.
    fn camera_record_today(&mut self, hands: [Option<Matrix34>; 2], to_vsync: f32, carry: super::held_twin::Carry) {
        let held = self.camera_reckon.held_hand().filter(|_| carry != super::held_twin::Carry::Turn);
        let Some(h) = held.filter(|h| hands[*h].is_some()) else {
            super::frame_clock::release();
            return;
        };
        let reading = super::frame_clock::read(Instant::now(), to_vsync);
        let (reshown, fps) = super::frame_clock::recorder_facts();
        crate::calcheck::held(crate::calcheck::Placement::Today, reading.map(|r| r.lag_s), reshown, fps, self.camera_hand_speed[h], 0.0, super::frame_clock::head_off_mm());
    }

    /// A change of what places the held camera's tools, said once (`vr-test.log`; stream A's recorder takes the same names).
    fn camera_note_path(&mut self, path: super::held_twin::HeldPath) {
        if self.camera_held_path != path {
            let known = if self.camera_clock2 { super::frame_clock::ready() } else { self.camera_twin.ready() };
            crate::overlay::vr_log::line(&format!("held twin: the camera's tools placed by {path:?} (was {:?}), VRChat's clock {}", self.camera_held_path, if known { "known" } else { "not learnt yet" })); // i18n: not shown (diagnostics)
            self.camera_held_path = path;
        }
    }

    /// Reposition (batch 1206, `camera_reposition`): a press freezes the tools where they are, shows the markers there and reads the eyes' pictures
    /// until enough agree on where VRChat's panel is, then puts the copy there (in the hand that holds it, or lying) and eases the tools onto it.
    /// With an avatar whose N4N0 draws the camera marks, they are asked for and the panel is found by them first. While the camera's Translate or
    /// QR code page is up (`camera_keep_wanted`), the marks stay up and the copy is kept on the panel ([`crate::overlay::orbit::camera_reposition::Keeper`]).
    /// Returns where the tools show this turn.
    pub(super) fn camera_reposition_turn(&mut self, steamvr: &vr::Client, head: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], frame: Option<Matrix34>, sandbox: bool, prediction: f32) -> Option<Matrix34> {
        use crate::overlay::orbit::camera_reposition::{self as rp, Outcome};
        let now = Instant::now();
        // SteamVR's clock at its newest frame (the last of the timings it keeps), to date the eyes' pictures by.
        let frame_clock = steamvr.compositor().ok().and_then(|c| {
            let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
            (c.frame_timings(&mut timings) == 1).then(|| (timings[0].system_time_s, timings[0].frame_index))
        });
        // The head and hands are SteamVR's for when this frame lights the displays (`prediction` ahead): kept dated so, as `camera_lag` dates them.
        let ahead = Duration::from_secs_f32(prediction.clamp(0.0, 0.1));
        // A stalled turn leaves the hands' moments since the last kept pose unseen, and a vote over them unknown (turn13's press 15: every
        // vote so, the hand still). SteamVR keeps its own pose history: asked for those moments, it fills them (seconds before now).
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| steamvr.controller_index(role));
        for h in 0..2 {
            if devices[h] != self.camera_history_devices[h] {
                self.camera_reposition.forget_history_device(h);
                if let Some((_, said)) = &mut self.camera_history_said { said[h + 1] = None; }
            }
        }
        self.camera_history_devices = devices;
        let missing = self.camera_reposition.missing_moments(now + ahead, now);
        if !missing.is_empty() {
            let mut kept = 0;
            for at in &missing {
                let mut past = [Pose::default(); MAX_DEVICES];
                let asked = Instant::now();
                steamvr.predicted_poses(Universe::Standing, signed_s(*at, asked), &mut past);
                let tracked = |d: u32| past.get(d as usize).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
                self.camera_reposition.historical_head(*at, asked, tracked(0));
                kept += self.camera_reposition.fill(*at, devices.map(|d| d.and_then(tracked))) as u32;
            }
            if sandbox {
                crate::overlay::vr_log::line(&format!("camera reposition: a stalled turn's {} moments asked of SteamVR's history, {kept} kept ({} in all)", missing.len(), self.camera_reposition.filled())); // i18n: not shown (diagnostics)
            }
        }
        self.camera_reposition.pending_anchor = self.camera_reckon.pending_anchor();
        let interrupted = self.camera_reposition.turn(now, head, hands, self.camera_reckon.held_hand(), frame_clock.map(|v| v.0), ahead);
        self.camera_history_turns = self.camera_history_turns.wrapping_add(1);
        if self.camera_history_turns % 6 == 0 {
            self.camera_history_check(steamvr);
        }
        if sandbox && self.camera_history_turns % 20 == 0 {
            self.camera_history_probe(steamvr, now, ahead);
        }
        self.camera_reposition.observe_frame(frame_clock.map(|v| v.1));
        self.camera_reposition.gripped(grips);
        if interrupted {
            // Votes cannot cross a tracking gap or holder change. When tracking was not lost,
            // keep `previous_mark` so post-carry marks can still establish transport via `rides`.
            if self.camera_reposition.is_tracking_lost() {
                let reader = self.camera_keeper.grab_reader.clone();
                self.camera_keeper.clear();
                if reader.is_aligned() { self.camera_keeper.grab_reader = reader; }
            } else {
                self.camera_keeper.clear_for_holder();
            }
        }
        let eye_to_head = [steamvr.eye_to_head(vr::compositor::Eye::Left), steamvr.eye_to_head(vr::compositor::Eye::Right)];
        let mirrors = [camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Left)), camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Right))];
        let eyes_now = head.map(|h| [space::compose(&h, &eye_to_head[0]), space::compose(&h, &eye_to_head[1])]);
        // A press is refused only when VRChat says the avatar has no marks; while it has not said (OSCQuery slow, just after an avatar change)
        // the press looks for them, and says what it found.
        let no_marks = self.camera_worn_marks_said == Some(false);
        let marks = self.camera_worn_marks;
        // The sandbox's lab: a drift injected into the copy, and/or a press, as if by the button.
        let lab = rp::lab_ask(sandbox);
        if let Some(keep) = lab.and_then(|ask| ask.keep) {
            self.camera_keep_lab = keep;
            crate::overlay::vr_log::line(&format!("camera reposition: the lab turned keeping {}", if keep { "on" } else { "off" })); // i18n: not shown (diagnostics)
        }
        let mut frame = match (lab, frame) {
            (Some(ask), Some(at)) if ask.by_mm != [0.0; 3] || ask.deg != [0.0; 3] => {
                let moved = crate::overlay::orbit::camera_reckon::then(&at, &rp::offset(ask.by_mm.map(|v| v / 1000.0), ask.deg));
                self.camera_reckon.move_copy(moved, hands);
                crate::overlay::vr_log::line(&format!("camera reposition: the lab moved the copy by {:?} mm and {:?}°", ask.by_mm, ask.deg)); // i18n: not shown (diagnostics)
                Some(moved)
            }
            _ => frame,
        };
        let pressed = self.panels.take_reposition() || lab.is_some_and(|ask| ask.press);
        if let Some(stall) = lab.and_then(|ask| ask.stall) {
            self.camera_lab_stall = (stall[0] > 0 && stall[1] > 0).then_some(stall);
            crate::overlay::vr_log::line(&format!("camera reposition: the lab stalls the overlay {} ms every {} turns", stall[0], stall[1])); // i18n: not shown (diagnostics)
        }
        if let Some([ms, every]) = self.camera_lab_stall.filter(|_| sandbox) {
            if self.camera_history_turns % every == 0 {
                std::thread::sleep(Duration::from_millis(ms as u64));
            }
        }
        if let Some(show) = lab.and_then(|ask| ask.markers) {
            rp::PRESS_MARKERS.store(show, std::sync::atomic::Ordering::Relaxed);
            crate::overlay::vr_log::line(&format!("camera reposition: the lab says a press shows our markers: {show}")); // i18n: not shown (diagnostics)
        }
        let holder = self.camera_reckon.held_hand();
        // The opening is read as a release is (batch 1213): the tools first show on VRChat's panel, whatever Reposition on grab says.
        let grab_window = (self.camera_grab_reposition && self.camera_grab_window.active(now, holder.is_some())) || self.camera_measuring.spawn_window(now);
        let unit_now = self.camera_reckon.unit();
        // The predicted avatar marks guide burst scheduling and the manual reader's choice of crop.
        let marks_in_view = |at: &Matrix34| {
            eyes_now.is_some_and(|eyes| (0..2).any(|k| rp::marks_in_view(&eyes[k], &mirrors[k], [1000.0, 1000.0], at, unit_now)))
        };
        // A press started before VRChat said whether the avatar has the marks, told now that it has none: ended with what to do.
        if self.camera_reposition.marks_answered(now, self.camera_worn_marks_said) {
            self.retire_looker();
            self.camera_press_trace = None;
            crate::overlay::vr_log::line(&format!("camera reposition: press {} ended: VRChat now says the avatar has no N4N0 camera marks; told to update N4N0", self.camera_reposition.number())); // i18n: not shown (diagnostics)
        }
        let idle = !self.camera_reposition.is_measuring();
        let gate = pressed.then(|| rp::press_gate(self.camera_capture_busy, self.camera_worn_marks_said, idle, self.camera_reposition.is_burst()));
        if gate == Some(rp::PressGate::Recording) {
            // A 3D picture or a recording runs (or counts down): the kit draws no marks into what it records, and none is asked for.
            self.camera_reposition.refuse(now, rp::Missed::Recording);
            crate::overlay::vr_log::line("camera reposition: pressed while a 3D picture or a recording runs: told to wait for its end"); // i18n: not shown (diagnostics)
        } else if gate == Some(rp::PressGate::NoMarks) {
            self.camera_reposition.no_marks(now);
            crate::overlay::vr_log::line(&format!("camera reposition: pressed on an avatar without N4N0's camera marks (VRChat says {:?}): told to update N4N0", self.camera_worn_marks_said)); // i18n: not shown (diagnostics)
        } else if gate == Some(rp::PressGate::Promote) {
            self.camera_reposition.promote(now);
            self.camera_press_trace = Some(rp::PressTrace::new(self.camera_reposition.number()));
            crate::overlay::vr_log::line(&format!("camera reposition: pressed while burst {} measures: it is the press now", self.camera_reposition.number())); // i18n: not shown (diagnostics)
        } else if gate == Some(rp::PressGate::Measure) {
            if let Some(at) = frame {
                // Our markers only while VRChat has not said the avatar has the marks (or the lab asks for them); Local User is not trusted
                // here: VRChat's echo of a change comes late (Enzo turns it on and presses within a second), so what a press finds says it.
                let markers = !self.camera_worn_marks || rp::PRESS_MARKERS.load(std::sync::atomic::Ordering::Relaxed);
                let in_view = if markers {
                    head.is_some_and(|h| rp::pattern_in_view(&space::compose(&h, &eye_to_head[0]), &mirrors[0], [1000.0, 1000.0], &rp::markers_in_room(&at, unit_now)).is_some())
                } else {
                    eyes_now.is_some()
                };
                self.camera_reposition.press(now, at, unit_now, holder, in_view, markers);
                let measuring = self.camera_reposition.is_measuring();
                // During a grab the marks are already drawn and the mirror reader is warm.
                // A manual press changes its aim and cadence this turn. Test-room presses
                // request a new diagnostic image pair, which belongs to that press alone.
                let reuse = measuring && self.camera_keeping && !sandbox && self.camera_looker.as_ref().is_some_and(|l| !l.finished());
                if !reuse { self.retire_looker(); }
                self.camera_keeping = false;
                if measuring {
                    let mut trace = rp::PressTrace::new(self.camera_reposition.number());
                    let (now_ns, now_at) = (orbiters_core::clock::now_ns(), Instant::now());
                    trace.push(serde_json::json!({ "kind": "press", "ns": now_ns, "copy": at.m, "unit": unit_now, "holder": holder, "markers": markers, "local_user": self.camera_local_user, "known": [self.camera_reposition.known().width, self.camera_reposition.known().way_up], "generation": self.camera_reposition.generation(), "kept": self.camera_reposition.kept_record(now_at, now_ns) }));
                    self.camera_press_trace = Some(trace);
                    if let Some(compositor) = (!reuse).then(|| steamvr.compositor().ok()).flatten() {
                        // The sandbox's evidence: the first pair read with every marker, beside its eye pictures.
                        self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), rp::lab_shots(sandbox)));
                    }
                }
                crate::overlay::vr_log::line(&format!("camera reposition: press {} {} ({}), N4N0's marks asked for, our markers {}, the copy at {:?} (unit {:.6}), head turning {:?}°/s, Local User said {:?}", self.camera_reposition.number(), if measuring { "measuring" } else { "the camera is not in view" }, match holder { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, if markers { "shown" } else { "not shown" }, [at.m[0][3], at.m[1][3], at.m[2][3]], unit_now, self.camera_reposition.head_turning(), self.camera_local_user)); // i18n: not shown (diagnostics)
            }
        }
        // `camera-follow`'s bursts ([`Self::ask_camera_measure`]): a press without the button, nothing shown, the result given back.
        if std::mem::take(&mut self.camera_burst_wanted) {
            let refused = if no_marks {
                Some(rp::Missed::NoMarks)
            } else if self.camera_capture_busy {
                Some(rp::Missed::Recording)
            } else if frame.is_none() {
                Some(rp::Missed::NotInView)
            } else {
                None
            };
            let asked = match (refused, frame) {
                (Some(_), _) | (None, None) => Err(refused.unwrap_or(rp::Missed::NotInView)),
                (None, Some(at)) => {
                    let fresh = !self.camera_reposition.is_measuring();
                    let asked = self.camera_reposition.burst(now, at, unit_now, holder, marks_in_view(&at));
                    if asked.is_ok() && fresh {
                        self.retire_looker();
                        self.camera_keeping = false;
                        if let Ok(compositor) = steamvr.compositor() {
                            self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), None));
                        }
                        crate::overlay::vr_log::line(&format!("camera reposition: burst {} measuring ({}), the copy at {:?}", self.camera_reposition.number(), match holder { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, [at.m[0][3], at.m[1][3], at.m[2][3]])); // i18n: not shown (diagnostics)
                    }
                    asked
                }
            };
            if let Err(why) = asked {
                let number = self.camera_reposition.refused_number();
                self.camera_measures.push(rp::Measure::Missed { number, why, burst: true });
                crate::overlay::vr_log::line(&format!("camera reposition: burst refused ({why:?})")); // i18n: not shown (diagnostics)
            }
        }
        if self.camera_reposition.is_measuring() {
            self.camera_reposition.cover_head_gaps(now, |at| {
                let asked = Instant::now();
                if asked.saturating_duration_since(at) > rp::HISTORY_REACH { return None; }
                let mut sample = [Pose::default(); MAX_DEVICES];
                steamvr.predicted_poses(Universe::Standing, signed_s(at, asked), &mut sample);
                sample[0].pose_is_valid.then_some(sample[0].device_to_absolute)
            });
            // Every turn's head and hands as dated for the press (`turn`: now + prediction), with SteamVR's clock and frame then.
            let generation = self.camera_reposition.generation();
            if let Some(trace) = self.camera_press_trace.as_mut() {
                trace.push(serde_json::json!({
                    "kind": "turn", "ns": orbiters_core::clock::now_ns(), "prediction_s": prediction,
                    "frame_clock": frame_clock, "head": head.map(|h| h.m), "hands": hands.map(|h| h.map(|p| p.m)),
                    "holder": holder, "generation": generation,
                }));
            }
            // Half the press gone with none of N4N0's marks: our markers too, to tell a camera out of view from an avatar that draws none.
            if self.camera_reposition.wants_markers(now) {
                if let Some(at) = frame {
                    self.camera_reposition.show_markers(at, unit_now);
                    crate::overlay::vr_log::line(&format!("camera reposition: press {}: no mark found by half its time, our markers shown too", self.camera_reposition.number())); // i18n: not shown (diagnostics)
                }
            }
            let frozen = self.camera_reposition.frozen();
            if let (Some(looker), Some(eyes)) = (self.camera_looker.as_ref(), eyes_now) {
                // The marks looked for where the latest measure by them put the panel, else where the copy is; our markers stay where they are drawn.
                let copy = frozen.or(frame.map(|f| (f, unit_now)));
                let aim_at = match self.camera_reposition.latest_marks() {
                    Some((panel, u, None)) => Some((panel, u)),
                    Some((panel, u, Some(h))) => hands[h].map(|hand| (crate::overlay::orbit::camera_reckon::then(&hand, &panel), u)).or(copy),
                    None => self.camera_reposition.carried_aim(hands).or_else(|| self.camera_reckon.search_aim(hands).map(|p| (p, unit_now))).or(copy),
                };
                if let Some(aim_at) = aim_at {
                    // Start with the believed panel whenever it projects into view, including on the first press.
                    let wide = !marks_in_view(&aim_at.0);
                    looker.aim(rp::Aim { record_grab: false, trace_press: self.camera_press_trace.as_ref().map(|t| t.number), markers: frozen.map(|(p, u)| rp::markers_in_room(&p, u)), believed: Some(aim_at), guided: self.panels.facts.camera.framing.is_active(), eyes, eye_to_head, mirrors, width_m: self.camera_reposition.width_or(aim_at.1), every: Duration::ZERO, wide, known: self.camera_reposition.known(), generation: self.camera_reposition.generation() });
                }
                let number = self.camera_reposition.number();
                for look in looker.take(&mut self.camera_reposition, now + ahead) {
                    // A keeper read in flight at the press still returns. Only reads
                    // started for this press may vote in it.
                    if self.camera_press_trace.is_some() && look.trace.as_ref().and_then(|v| v["press"].as_u64()) != Some(number as u64) { continue; }
                    self.camera_reposition.looked(look.marks, look.markers[0], look.panel);
                    if let (Some(trace), Some(line)) = (self.camera_press_trace.as_mut(), look.trace) {
                        trace.push(line);
                    }
                    // Each look's line is the reader's own (the flight recorder); here, whether the measure kept it, and the hand it was put in.
                    if let Ok(m) = look.result {
                        let vote = self.camera_reposition.measured(&m);
                        if let Err(why) = vote {
                            crate::calcheck::refused_said(crate::calcheck::Corrector::CameraVote, why);
                        }
                        let record = match vote {
                            Ok(()) => serde_json::json!({ "kind": "vote", "ns": orbiters_core::clock::now_ns(), "frame_index": m.frame_index, "kept": self.camera_reposition.last_sample_record(now, orbiters_core::clock::now_ns()) }),
                            Err(why) => serde_json::json!({ "kind": "vote", "ns": orbiters_core::clock::now_ns(), "frame_index": m.frame_index, "aside": why }),
                        };
                        if let Some(trace) = self.camera_press_trace.as_mut() {
                            trace.push(record);
                        }
                        match vote {
                            Ok(()) => crate::overlay::vr_log::line(&format!("camera reposition: {number} kept {}", self.camera_reposition.last_sample(now).unwrap_or_default())), // i18n: not shown (diagnostics)
                            Err(why) => crate::overlay::vr_log::line(&format!("camera reposition: {number} left a measure aside: {why}")), // i18n: not shown (diagnostics)
                        }
                    }
                }
            }
            let number = self.camera_reposition.number();
            let was_burst = self.camera_reposition.is_burst();
            let decided = self.camera_reposition.decide(now);
            if let Some(outcome) = decided {
                // The press's record ends with its outcome and is written ([`rp::PressTrace`]); a burst keeps none.
                if let Some(short) = self.camera_reposition.tally().and_then(|t| t.short()) {
                    crate::overlay::vr_log::line(&format!("camera reposition: {number} ended {short}")); // i18n: not shown (diagnostics)
                }
                // Kept only while the VR motion recorder is on in Settings (off by default).
                if let Some(mut trace) = self.camera_press_trace.take().filter(|_| !was_burst && crate::flight::on()) {
                    trace.push(serde_json::json!({ "kind": "outcome", "ns": orbiters_core::clock::now_ns(), "outcome": format!("{outcome:?}"), "votes": self.camera_reposition.tally_record(), "took_ms": self.camera_reposition.took(now).as_millis() as u64, "hands_now": hands.map(|h| h.map(|p| p.m)), "copy_now": frame.map(|f| f.m) }));
                    trace.write(orbiters_core::paths::logs_dir().join("flight"));
                }
            }
            match decided {
                Some(Outcome::Put { held, panel, unit: measured_unit, pictures, by, stereo, at: moment, hand: hand_then, burst, rides }) => {
                    self.retire_looker();
                    let took = self.camera_reposition.took(now);
                    let room_then = hand_then.map_or(panel, |h| crate::overlay::orbit::camera_reckon::then(&h, &panel));
                    self.camera_measures.push(rp::Measure::Put { number, at: moment, held, hand: hand_then, panel, room: room_then, unit: measured_unit, pictures, stereo, took, burst, rides });
                    if held != holder {
                        // The pictures contradict the holder believed: the panel moved with a hand we believed did not hold it, or stayed put while
                        // the hand we believed held it moved (round 3: VRChat may stop saying the camera is held while it still is).
                        crate::overlay::vr_log::line(&format!("camera reposition: {number}: the marks say {rides:?} while the camera was believed {}: measured {}", match holder { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, match held { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" })); // i18n: not shown (diagnostics)
                    }
                    // Where it is now: in the hand holding it now (the measure followed the camera into it), or where it lies.
                    let room = match held {
                        Some(h) => hands[h].map(|pose| crate::overlay::orbit::camera_reckon::then(&pose, &panel)),
                        None => Some(panel),
                    };
                    let plane = frozen.map(|(p, _)| p).or(frame);
                    if burst {
                        // A burst's result moves nothing here: its way up is not kept.
                        self.camera_reposition.placement_dropped();
                        let off = room.zip(plane).map(|(r, p)| (rp::apart_m(&r, &p) * 1000.0, rp::turned_deg(&r, &p)));
                        crate::overlay::vr_log::line(&format!("camera reposition: burst {number} measured by {by:?}, {pictures} pictures agreeing ({stereo} by both eyes), the tools {off:?} (mm, °) off, given to the ride")); // i18n: not shown (diagnostics)
                    } else if let (Some(room), Some(plane)) = (room, plane) {
                        // Measured in no hand where a grip press we judged out of reach (against the panel as we believed it) reaches it:
                        // VRChat gave it that hand (turn11's press 44). Put in it.
                        let retaken = if held.is_none() { self.camera_reckon.retake(&room, hands) } else { None };
                        let held = match retaken {
                            Some(h) => {
                                crate::overlay::vr_log::line(&format!("camera reposition: press {number} measured in no hand, but the {} hand's grip press, judged out of reach of where the tools were, reaches the panel measured: put in that hand", if h == 0 { "left" } else { "right" })); // i18n: not shown (diagnostics)
                                Some(h)
                            }
                            None => held,
                        };
                        let (by_m, deg) = (rp::apart_m(&room, &plane), rp::turned_deg(&room, &plane));
                        // Exactly there, at its measured width. Nothing is kept for the avatar's next openings: what drifted since this
                        // opening is not where the camera opens (the sandbox, 2026-12-05: kept, an injected drift became the next opening's).
                        self.camera_reckon.shift([0.0; 3], Some(rp::width_m(measured_unit)));
                        if self.camera_grab_reposition {
                            self.camera_reckon.put_marks(held, room, hands, match rides { rp::Rides::Hand(h) => Some(h), _ => None });
                        } else {
                            self.camera_reckon.put(held, room, held.and_then(|h| hands[h]));
                        }
                        self.camera_resync.repositioned();
                        self.camera_blend = None;
                        self.camera_measuring.marks_placed();
                        // Exactly on VRChat's camera is what was asked: what the person had dragged is over, from where it had put the tools.
                        let from = self.tools_drag.placed(orbiters_core::settings::CameraToolsOn::Camera, &plane);
                        self.tools_drag.confirmed();
                        if self.tools_drag.forget(orbiters_core::settings::CameraToolsOn::Camera) {
                            self.save_tools();
                        }
                        self.camera_reposition_ease = Some((now, crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&room), &from), rp::EASE));
                        crate::flight::event("reposition", held, Some(by_m), None); // i18n: not shown (flight recorder)
                        self.camera_reposition.done(now, by_m, deg, by);
                        self.camera_reposition.placement_applied();
                        let cost = self.camera_reposition_cost.take();
                        crate::overlay::vr_log::line(&format!("camera reposition: press {number} put on VRChat's panel by {by:?}, {:.1} mm and {:.2}° from where the tools were, {pictures} pictures agreeing ({stereo} by both eyes), in {} ms, width {:.1} mm, held {held:?}; put at {:?}, x {:?}, z {:?}", by_m * 1000.0, deg, took.as_millis(), rp::width_m(measured_unit) * 1000.0, [room.m[0][3], room.m[1][3], room.m[2][3]], [room.m[0][0], room.m[1][0], room.m[2][0]], [room.m[0][2], room.m[1][2], room.m[2][2]])); // i18n: not shown (diagnostics)
                        if sandbox {
                            let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "press": number, "by_mm": by_m * 1000.0, "deg": deg, "pictures": pictures, "stereo": stereo, "ms": took.as_millis() as u64, "held": held, "before": plane.m, "after": room.m, "width_m": rp::width_m(measured_unit), "method": format!("{by:?}"), "look_ms": cost });
                            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-reposition.jsonl")) {
                                use std::io::Write;
                                let _ = writeln!(file, "{line}");
                            }
                        }
                    } else {
                        // Measured, but the hand holding it now is not tracked: nothing moved, and the line does not say it did.
                        self.camera_reposition.placement_dropped();
                        self.camera_reposition.say_missed(now, rp::Missed::NotFound);
                        crate::overlay::vr_log::line(&format!("camera reposition: press {number} measured, but the holding hand is not tracked now: nothing moved")); // i18n: not shown (diagnostics)
                    }
                }
                Some(Outcome::Missed(why)) => {
                    let (cost, looks) = self.camera_looker.as_ref().map(|l| l.cost()).unwrap_or_default();
                    let seen = self.camera_reposition.looks;
                    let why = rp::missed_said(why, self.camera_local_user, self.camera_worn_marks_said, &seen);
                    let burst = was_burst;
                    if !burst {
                        self.camera_reposition.say_missed(now, why);
                        // The flight record of a press that missed: its last failed look's eye crops and geometry.
                        // Its eye crops are pictures of what the headset showed: kept in the VR sandbox only, never by the motion
                        // recorder of Settings, which keeps motion alone (batch 1215).
                        if let Some(looker) = self.camera_looker.as_ref().filter(|_| sandbox) {
                            let stem = format!("{}-reposition-{number}", crate::controller::unix_ms());
                            if looker.write_failed(&orbiters_core::paths::logs_dir().join("flight"), &stem) {
                                crate::overlay::vr_log::line(&format!("camera reposition: press {number}'s last failed look being written as flight/{stem}")); // i18n: not shown (diagnostics)
                            } else {
                                crate::overlay::vr_log::line(&format!("camera reposition: press {number} left no failed look to keep (every look measured; the measures were left aside or disagreed)")); // i18n: not shown (diagnostics)
                            }
                        }
                    }
                    self.camera_measures.push(rp::Measure::Missed { number, why, burst });
                    crate::overlay::vr_log::line(&format!("camera reposition: {number}: {looks} looks, each read in {:.0} ms, found in {:.1} ms, solved in {:.1} ms on average; seen {seen:?}", cost[0], cost[1], cost[2])); // i18n: not shown (diagnostics)
                    self.retire_looker();
                    crate::overlay::vr_log::line(&format!("camera reposition: {} {number}: nothing put ({why:?}) after {} ms", if burst { "burst" } else { "press" }, self.camera_reposition.took(now).as_millis())); // i18n: not shown (diagnostics)
                }
                None => {}
            }
            let keep_from = self.camera_measures.len().saturating_sub(16);
            self.camera_measures.drain(..keep_from);
            // Our markers up: everything stays where it was frozen. Else the tools ride as they do, onto the panel once put.
            if let Some((plane, _)) = self.camera_reposition.frozen() {
                rp::PATTERN_UP.store(true, std::sync::atomic::Ordering::Relaxed);
                return Some(plane);
            }
            rp::PATTERN_UP.store(false, std::sync::atomic::Ordering::Relaxed);
            if self.camera_reposition.is_measuring() {
                return self.camera_reckon.where_now(hands).or(frame).map(|f| self.reposition_eased(now, f));
            }
            if decided.is_some() {
                frame = self.camera_reckon.where_now(hands).or(frame);
            }
        }
        rp::PATTERN_UP.store(false, std::sync::atomic::Ordering::Relaxed);
        // Kept on the panel by N4N0's marks while the camera's Translate or QR code page is up.
        // The opening's reading runs before the tools show (batch 1213): offered then by the opening itself (`awaiting_marks` needs the eyes'
        // pictures readable), not by the tools shown.
        let spawn_offered = self.camera_measuring.reading_marks(now) && !self.camera_lining;
        let keeping = (self.camera_keep_wanted || self.camera_keep_lab || (grab_window && (self.camera_keep_offered || spawn_offered)))
            && !self.camera_capture_busy && !self.panels.lining_up() && marks && frame.is_some() && eyes_now.is_some();
        if keeping != self.camera_keeping {
            self.camera_keeping = keeping;
            self.camera_keep_frame_time = Duration::ZERO;
            self.camera_keep_interval = Some(now);
            self.camera_keep_tally = (0, 0, None);
            self.camera_keeper.clear_for_keep_toggle();
            self.retire_looker();
            if keeping {
                if let Ok(compositor) = steamvr.compositor() {
                    self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), rp::lab_shots(sandbox)));
                }
            }
            crate::overlay::vr_log::line(&format!("camera reposition: {} by N4N0's marks", if keeping { "kept on VRChat's panel" } else { "no longer kept" })); // i18n: not shown (diagnostics)
        }
        // The keeper's reader stopped (its graphics device lost, say) while keeping is wanted: started again, at most every 2 s doubling to
        // 30 s (Astra 2026-12-06: a reader that failed once left Translate uncorrected until the mode was turned off and on).
        if keeping && self.camera_looker.as_ref().is_none_or(|l| l.finished()) {
            let (next, wait) = self.camera_looker_retry;
            if next.is_none_or(|t| now >= t) {
                self.retire_looker();
                if let Ok(compositor) = steamvr.compositor() {
                    self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), None));
                }
                let wait = if next.is_none() { Duration::from_secs(2) } else { (wait * 2).min(Duration::from_secs(30)) };
                self.camera_looker_retry = (Some(now + wait), wait);
                crate::overlay::vr_log::line(&format!("camera keeper: its reader had stopped: started again (next try in {} s at the soonest)", wait.as_secs())); // i18n: not shown (diagnostics)
            }
        } else if !keeping {
            self.camera_looker_retry = (None, Duration::ZERO);
        }
        if let (true, Some(at), Some(eyes)) = (keeping, frame, eyes_now) {
            let validating = Instant::now();
            let unit = self.camera_reckon.unit();
            let held = self.camera_reckon.held_hand();
            let hand = held.and_then(|h| hands[h]);
            let copy = match (held, hand) {
                (Some(_), Some(hand)) => Some(crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&hand), &at)),
                (Some(_), None) => None,
                (None, _) => Some(at),
            };
            let grab_only = grab_window && !self.camera_keep_wanted && !self.camera_keep_lab;
            let view = copy.zip(head).map(|(copy, head)| rp::GrabView { held, copy, unit, head, hands });
            let looking = !grab_only || view.is_some_and(|v| self.camera_keeper.grab_reader.looking(now, v));
            let every = if grab_only { rp::GRAB_EVERY } else { rp::KEEP_EVERY };
            let mut fresh = false;
            if let Some(looker) = self.camera_looker.as_ref() {
                if looking {
                    let aim = self.camera_keeper.marks_aim(now, held, hands).unwrap_or_else(|| (self.camera_reckon.search_aim(hands).unwrap_or(at), unit));
                    looker.aim(rp::Aim { record_grab: sandbox && grab_only, trace_press: None, markers: None, believed: Some(aim), guided: self.panels.facts.camera.framing.is_active(), eyes, eye_to_head, mirrors, width_m: self.camera_reposition.width_or(aim.1), every, wide: false, known: self.camera_reposition.known(), generation: self.camera_reposition.generation() });
                    for look in looker.take(&mut self.camera_reposition, now + ahead) {
                        let is_marks = look.result.as_ref().is_ok_and(|m| m.method == rp::Method::Marks);
                        let kept = look.result.and_then(|m| {
                            if self.camera_reckon.marks_control && m.method != rp::Method::Marks {
                                return Err("only the camera marks can confirm this placement"); // i18n: not shown (diagnostics)
                            }
                            self.camera_reposition.kept_measure(&mut self.camera_keeper, now, &m, held)
                        });
                        if let Err(why) = kept {
                            crate::calcheck::refused_said(crate::calcheck::Corrector::Keeper, why);
                        }
                        if let Some(optics) = look.trace {
                            crate::flight::push(crate::flight::Rec::GrabLook { t: crate::flight::now(), optics, held, refused: kept.err() });
                        }
                        let tally = &mut self.camera_keep_tally;
                        match kept {
                            Ok(()) => {
                                fresh = true;
                                tally.0 += 1;
                            }
                            Err(why) => {
                                tally.1 += 1;
                                tally.2 = Some(why);
                            }
                        }
                        if is_marks && self.camera_reckon.pending_anchor().is_some()
                            && held.is_some_and(|h| self.camera_keeper.marks_ride_hand(&self.camera_reposition, h))
                        {
                            self.camera_reckon.confirmed_transport();
                            crate::overlay::vr_log::line(&format!("camera reckon: grab confirmed by N4N0's marks (hand {held:?})")); // i18n: not shown (diagnostics)
                        }
                    }
                } else {
                    looker.rest();
                }
                self.camera_keep_frame_time += validating.elapsed();
                // Readback, disc finding and the optical fit are on the reader. Measure the
                // overlay thread separately, including polls that did not deliver a picture.
                if self.camera_keep_interval.is_some_and(|t| now.duration_since(t) >= Duration::from_secs(2)) {
                    let (cost, n) = looker.cost();
                    let (ok, not, why) = std::mem::take(&mut self.camera_keep_tally);
                    let since = self.camera_keep_interval.replace(now).unwrap_or(now);
                    let frame_ms_s = std::mem::take(&mut self.camera_keep_frame_time).as_secs_f32() * 1000.0 / now.duration_since(since).as_secs_f32();
                    let why = why.or(self.camera_keeper.waiting_for_hand.then_some(rp::HANDS_UNRESOLVED));
                    crate::overlay::vr_log::line(&format!("camera keeper: {ok} measures kept, {not} not ({why:?}), held {held:?}, head turning {:?}°/s, looks read in {:.0} ms and found in {:.1} ms ({n}), checks on the overlay {frame_ms_s:.2} ms/s, reading {looking}", self.camera_reposition.head_turning(), cost[0], cost[1])); // i18n: not shown (diagnostics)
                }
            }
            if !fresh { return frame.map(|f| self.reposition_eased(now, f)); }
            let validating = Instant::now();
            let decided = copy.map(|copy| self.camera_keeper.decide(&self.camera_reposition, now, &copy, unit, held));
            self.camera_keep_frame_time += validating.elapsed();
            if matches!(decided, Some(None)) && self.camera_keeper.confirmed == Some((now, rp::Method::Marks)) {
                if self.camera_reckon.pending_anchor().is_some() {
                    self.camera_reckon.put_marks(held, at, hands, self.camera_keeper.carrier);
                }
                if grab_only {
                    if let Some(v) = view { self.camera_keeper.grab_reader.aligned(v); }
                }
                marks_confirmed(&mut self.camera_measuring, &mut self.camera_resync);
                if self.tools_drag.confirmed() {
                    self.save_tools();
                }
            }

            if let Some((at, panel)) = self.camera_keeper.oriented.take() {
                self.camera_reposition.set_direction(at, panel);
            }
            if let Some(unit) = self.camera_keeper.measured_unit.take() {
                self.camera_reposition.width_measured(unit);
            }
            if let Some(Some((panel, kept_unit, by, stereo, to))) = decided {
                let believed = held;
                let (held, hand) = (to, to.and_then(|h| hands[h]));
                if held.is_some() && hand.is_none() {
                    self.camera_keep_tally.1 += 1;
                    self.camera_keep_tally.2 = Some("a put asked for, but the hand the marks say holds it is not tracked: not put"); // i18n: not shown (diagnostics)
                    return frame.map(|f| self.reposition_eased(now, f));
                }
                if to != believed {
                    crate::overlay::vr_log::line(&format!("camera keeper: the marks say the panel is {} while it was believed {}: kept there", match to { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, match believed { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" })); // i18n: not shown (diagnostics)
                }
                self.camera_keeper.applied();
                let room = hand.map_or(panel, |hand| crate::overlay::orbit::camera_reckon::then(&hand, &panel));
                let (by_m, deg) = (rp::apart_m(&room, &at), rp::turned_deg(&room, &at));
                // Most measures by both eyes: their width too (one eye's is the width believed; Astra 2026-12-06: the kept unit was dropped).
                if stereo {
                    self.camera_reckon.shift([0.0; 3], Some(rp::width_m(kept_unit)));
                }
                // Where the marks see it while it still lies where it opened is where VRChat opens it for this avatar: kept for the next
                // openings, so their first frame is there rather than at the guess (batch 1227). Once per opening, before any hand took it,
                // never over the person's own lining up; a panel moved since (a grab, a drift) is not where it opens.
                if by == rp::Method::Marks && held.is_none() && !self.camera_measuring.by_person && !self.camera_measuring.fit_kept_by_marks {
                    if let Some(fit) = self.camera_reckon.fit_seen_where_opened(&room, self.camera_reckon.width_m()) {
                        self.camera_measuring.fit_kept_by_marks = true;
                        let kept = Self::save_camera_fit(self.camera_measuring.avatar.as_deref(), Some(fit), false);
                        crate::overlay::vr_log::line(&format!("camera keeper: where the marks saw it open kept for the next openings ({kept:?})")); // i18n: not shown (diagnostics)
                    }
                }
                if self.camera_grab_reposition {
                    self.camera_reckon.put_marks(held, room, hands, self.camera_keeper.carrier);
                } else {
                    self.camera_reckon.put(held, room, held.and_then(|h| hands[h]));
                }
                if grab_only && by == rp::Method::Marks {
                    if let Some(v) = view {
                        self.camera_keeper.grab_reader.aligned(rp::GrabView { held, copy: panel, unit: self.camera_reckon.unit(), ..v });
                    }
                }
                self.camera_resync.repositioned();
                self.camera_blend = None;
                self.camera_measuring.marks_placed();
                // Shown since the opening's first frame (batch 1227): under a pixel at the eye at once, else glided at a bounded speed.
                let eye_m = head.map_or(0.5, |h| (0..3).map(|i| (h.m[i][3] - room.m[i][3]).powi(2)).sum::<f32>().sqrt());
                let glide = if self.camera_measuring.shown_once { rp::correction_glide(rp::seen_mrad(&at, &room, eye_m)) } else { None };
                self.camera_reposition_ease = glide.map(|over| (now, crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&room), &at), over));
                self.tools_corrected(&crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&at), &room));
                crate::overlay::vr_log::line(&format!("camera keeper: put back on VRChat's panel by {by:?}, {:.1} mm and {:.2}° off ({} puts){}", by_m * 1000.0, deg, self.camera_keeper.puts, if self.camera_measuring.shown_once { "" } else { ", before the tools showed at this opening" })); // i18n: not shown (diagnostics)
                if sandbox {
                    let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "kept": true, "by_mm": by_m * 1000.0, "deg": deg, "held": held, "before": at.m, "after": room.m, "method": format!("{by:?}"), "look_ms": self.camera_looker.as_ref().map(|l| l.cost()) });
                    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-reposition.jsonl")) {
                        use std::io::Write;
                        let _ = writeln!(file, "{line}");
                    }
                }
                return Some(self.reposition_eased(now, room));
            }
        }
        frame.map(|f| self.reposition_eased(now, f))
    }

    /// The tools eased from where they were onto what Reposition measured, over the ease's time ([`crate::overlay::orbit::camera_reposition::EASE`] after a press,
    /// [`crate::overlay::orbit::camera_reposition::KEEP_EASE`] when kept).
    pub(super) fn reposition_eased(&mut self, now: Instant, frame: Matrix34) -> Matrix34 {
        let Some((at, before, over)) = self.camera_reposition_ease else { return frame };
        let left = 1.0 - now.saturating_duration_since(at).as_secs_f32() / over.as_secs_f32();
        if left <= 0.0 {
            self.camera_reposition_ease = None;
            return frame;
        }
        crate::overlay::orbit::camera_reposition::eased(&frame, &before, left)
    }

    /// `camera-follow` (b1207/camera-follow-2): asks for a burst measure of VRChat's camera panel, at a take, a pass or a re-take. Safe to call
    /// as often as wanted: one runs at a time (asked while one runs, that one answers), it shows nothing of ours and moves nothing, and the
    /// avatar's marks flash only while it measures (about 0.1 to 0.3 s, 0.9 s at most). The answer comes through [`Self::take_camera_measures`].
    #[allow(dead_code)]
    pub(crate) fn ask_camera_measure(&mut self) {
        self.camera_burst_wanted = true;
    }

    /// Every press's and burst's result since the last call (oldest first): the panel in the hand that held it at its picture's moment, that
    /// hand's pose then and the moment, or why nothing was measured.
    #[allow(dead_code)]
    pub(crate) fn take_camera_measures(&mut self) -> Vec<crate::overlay::orbit::camera_reposition::Measure> {
        std::mem::take(&mut self.camera_measures)
    }

    /// Every 6th turn: SteamVR's pose as it said it for the moment of the previous check (asked with no prediction then), beside what its
    /// history says for that moment now and what it says for now ([`crate::overlay::orbit::camera_reposition::Reposition::history_checked`]); the fill of
    /// stalled turns runs only once the history is seen to answer for the past. Not against the poses kept for the votes: those are dated
    /// at their prediction's target, and where SteamVR predicts no motion (turn14's sandbox controllers report no velocity) they lag that
    /// dating by the prediction (22 ms measured), which turned every check of a moving hand against a right history.
    pub(super) fn camera_history_check(&mut self, steamvr: &vr::Client) {
        let devices = self.camera_history_devices;
        let ask = |seconds: f32| {
            let mut poses = [Pose::default(); MAX_DEVICES];
            steamvr.predicted_poses(Universe::Standing, seconds, &mut poses);
            let tracked = |d: Option<u32>| d.and_then(|d| poses.get(d as usize)).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
            [tracked(Some(0)), tracked(devices[0]), tracked(devices[1])]
        };
        let now = Instant::now();
        let current = ask(0.0);
        // Like with like (batch 1227 B): what history said of a moment 20 ms back, against what it says of the same moment later. A
        // zero-second ask is SteamVR's extrapolation of its last sample (Virtual Desktop sends speeds): compared with history's own
        // samples it disagreed on every hard turn, and trust flapped 30 times a hand in a session.
        let back = Duration::from_millis(HISTORY_SAID_BACK_MS);
        let said = ask(-(back.as_secs_f32()));
        let Some((at, then_said)) = self.camera_history_said.replace((now.checked_sub(back).unwrap_or(now), said)) else { return };
        if now.saturating_duration_since(at) > Duration::from_millis(150) {
            return;
        }
        // Compare with the local linear and angular speed at the date being checked. Express the
        // 10 ms uncertainty as actual motion in those 10 ms on either side, also near a stop or reversal.
        let margin = Duration::from_millis(10);
        let past = ask(signed_s(at, Instant::now()));
        let around = [at - margin, at + margin].map(|t| ask(signed_s(t, Instant::now())));
        let was = self.camera_reposition.history_record();
        self.camera_reposition.history_checked(then_said, past, current, around);
        let record = self.camera_reposition.history_record();
        for (i, device) in ["head", "left hand", "right hand"].into_iter().enumerate() { // i18n: not shown (history diagnostic)
            if (record[i].0 >= 3) != (was[i].0 >= 3) {
                crate::overlay::vr_log::line(&format!("camera reposition: {device} pose history {} ({:?} checks), [error mm, deg, allowed mm, deg] {:?}", if record[i].0 >= 3 { "trusted" } else { "untrusted" }, record[i], self.camera_reposition.history_delta[i])); // i18n: not shown (diagnostics)
            }
        }
    }

    /// The sandbox's proof that SteamVR's pose history answers for past moments (the fill of [`crate::overlay::orbit::camera_reposition::Reposition::fill`]):
    /// every 20th turn, the poses this overlay kept at moments 0-500 ms back, beside what SteamVR's history says for the same moments, and
    /// what each ask cost. One line per moment in `camera-history.jsonl`.
    pub(super) fn camera_history_probe(&mut self, steamvr: &vr::Client, now: Instant, ahead: Duration) {
        use crate::overlay::orbit::camera_reposition::{apart_m, turned_deg};
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| steamvr.controller_index(role));
        let now_ns = orbiters_core::clock::now_ns();
        let mut lines = String::new();
        for age_ms in [0u64, 12, 25, 50, 75, 100, 130, 160, 200, 300, 500] {
            let Some(wanted) = (now + ahead).checked_sub(Duration::from_millis(age_ms)) else { continue };
            let Some((at, head, hands, speeds)) = self.camera_reposition.kept_before(wanted) else { continue };
            let mut past = [Pose::default(); MAX_DEVICES];
            let asked = Instant::now();
            steamvr.predicted_poses(Universe::Standing, signed_s(at, now), &mut past);
            let cost_us = asked.elapsed().as_secs_f32() * 1e6;
            let tracked = |d: Option<u32>| d.and_then(|d| past.get(d as usize)).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
            let past_head = past[0].pose_is_valid.then_some(past[0].device_to_absolute);
            let past_hands = devices.map(tracked);
            let diff = |a: Option<Matrix34>, b: Option<Matrix34>| a.zip(b).map(|(a, b)| [apart_m(&a, &b) * 1000.0, turned_deg(&a, &b)]);
            let ns = if at >= now { now_ns.saturating_add(at.duration_since(now).as_nanos() as u64) } else { now_ns.saturating_sub(now.duration_since(at).as_nanos() as u64) };
            let line = serde_json::json!({
                "ns": now_ns, "at_ns": ns, "age_ms": age_ms, "back_s": signed_s(at, now), "cost_us": cost_us, "turn": self.camera_history_turns,
                "head_mm_deg": diff(Some(head), past_head), "hands_mm_deg": [diff(hands[0], past_hands[0]), diff(hands[1], past_hands[1])],
                "speeds_mps": speeds, "kept": { "head": head.m, "hands": hands.map(|h| h.map(|h| h.m)) },
                "past": { "head": past_head.map(|h| h.m), "hands": past_hands.map(|h| h.map(|h| h.m)) }, "filled": self.camera_reposition.filled(),
            });
            lines.push_str(&line.to_string());
            lines.push('\n');
        }
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-history.jsonl")) {
            let _ = file.write_all(lines.as_bytes());
        }
    }

    /// A press's (or the keeper's) reader stops; it is joined once finished (or at teardown).
    /// The overlay paused (SteamVR's dashboard up, VRChat loading, the menus turned off or VRChat gone), even before the tools first showed (CT1):
    /// nothing of the camera is read or asked for until it is back. The press or reading under way ends, the keeper and the grab's verification
    /// are let go, the marks reader and the outline watch stop, and the marks are no longer asked of the avatar. A close said meanwhile is taken
    /// at once. The panel itself (where the camera lies, held or not) is kept: at the return it is read again ([`Measuring::resumed`]).
    pub(super) fn camera_pause(&mut self, cx: &mut Cx<'_, '_>) {
        let reading = self.camera_keeping || self.camera_looker.is_some() || self.camera_reposition.is_measuring() || self.camera_watch.is_some();
        if reading || (!self.camera_paused && self.camera_reckon.opened()) {
            self.camera_grab_window = Default::default();
            self.camera_stereo_sighting = None;
            self.camera_reposition.cancel();
            self.camera_reposition_ease = None;
            self.camera_keeping = false;
            self.camera_keeper.clear();
            self.retire_looker();
            if self.camera_reckon.marks_control || self.camera_reckon.pending_anchor().is_some() {
                self.camera_reckon.end_verification();
            }
            self.retire_spotter();
            self.camera_measuring.awaiting_spot = false;
            if let Some(watch) = self.camera_watch.take() {
                watch.stop();
                self.camera_retired.push(watch);
            }
            self.camera_paused = self.camera_reckon.opened();
            if reading {
                crate::overlay::vr_log::line("camera reckon: the overlay is paused: the camera's reading stops and the marks are no longer asked for"); // i18n: not shown (diagnostics)
            }
        }
        // VRChat's camera closed while paused: closed now, not at the return (and a new opening then is one).
        let camera = cx.snap.camera_open_said;
        if camera != Some(true) && self.camera_was == Some(true) {
            self.camera_was = camera;
            self.camera_reckon.clear();
            self.camera_resync = Default::default();
            self.camera_sighting = None;
            self.camera_measuring = Measuring::default();
            self.camera_drag = None;
            self.camera_lining = false;
            self.panels.end_line_up();
            self.camera_paused = false;
        }
        if let Some(status) = camera_marks_withdrawn(self.told.as_ref()) {
            cx.backend.orbit_status(status.clone());
            self.told = Some(status);
        }
    }

    pub(super) fn retire_looker(&mut self) {
        if let Some(looker) = self.camera_looker.take() {
            self.camera_reposition_cost = Some(looker.cost());
            looker.stop();
            self.camera_lookers_retired.push(looker);
        }
    }

    /// After each step of the copy: VRChat's own pose of its panel, whenever one came, puts the copy back on it (`camera_reckon::Resync`).
    /// VRChat's world learnt with an offset of the copy's own (where we laid it at the opening, carried since): moved by it and kept for the
    /// avatar, as a sighting would be, unless the person lined the tools up by hand (theirs wins: that offset is kept instead).
    pub(super) fn camera_resync_turn(&mut self, frame: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], happened: &crate::overlay::orbit::camera_reckon::Happened, prediction_s: f32) -> Option<Matrix34> {
        use crate::overlay::orbit::camera_reckon::{camera_pose_since, Resynced};
        let now = Instant::now();
        let ahead = Duration::from_secs_f32(prediction_s.clamp(0.0, 0.1));
        let prediction = if self.camera_reckon.pending_anchor().is_some() {
            self.camera_reckon.search_aim(hands).or(frame)
        } else { frame };
        // The hands (and so the copy) are SteamVR's prediction `ahead` of now: a pose dated by VRChat's frame clock is compared with the copy
        // for its own moment (batch 1227 D).
        self.camera_resync.turn_for(now, ahead, prediction, hands, grips, happened);
        // N4N0's marks own the copy only on an avatar that has them (batch 1227 D: any grip press switched VRChat's own word off, also on an
        // avatar without them, and the resync never spoke in a session).
        let marks_own = self.camera_reckon.marks_control && self.camera_worn_marks;
        let mut done = Vec::new();
        if let Some((ns, pose, options)) = camera_pose_since(self.camera_pose_seen_ns) {
            self.camera_pose_seen_ns = ns;
            let consumed = orbiters_core::clock::now_ns();
            let received = now.checked_sub(Duration::from_nanos(consumed.saturating_sub(ns))).unwrap_or(now);
            crate::flight::push(crate::flight::Rec::CameraPose { t: consumed, received: ns, pose, smooth: options.smooth, level: options.level });
            self.camera_session.vrchat(now, received, pose, options.smooth, options.level);
            // The lens flying apart from its panel (a 3D capture) proves no grab of the panel (batch 1235).
            if self.camera_reckon.pending_anchor().is_some() && !self.camera_resync.lens_is_away(received) && now.saturating_duration_since(received) < Duration::from_millis(90) {
                if let Some(predicted) = self.camera_resync.pickup_prediction_at(received, ahead) {
                    if self.camera_reckon.camera_motion_options(received, pose, predicted, self.camera_resync.world.as_ref().map(|w| w.scale), options) {
                        crate::overlay::vr_log::line(&format!("camera reckon: grab confirmed by VRChat's camera pose (hand {:?}, smooth {:?}, level {:?})", self.camera_reckon.held_hand(), options.smooth, options.level)); // i18n: not shown (diagnostics)
                    }
                }
            }
            if !marks_own {
                // The VRChat frame that sent it, by the process's clock of VRChat's frames (fed each turn while the camera is open).
                let made = if self.camera_clock2 { super::frame_clock::with(|twin| if twin.ready() { twin.sent_by_frame(received) } else { None }) } else if self.camera_twin.ready() { self.camera_twin.sent_by_frame(received) } else { None };
                done.extend(self.camera_resync.heard_dated(received, made, pose, options, &mut self.camera_reckon));
                if let Some((by, deg, _)) = self.camera_resync.last_off.take() {
                    if crate::calcheck::on() {
                        crate::calcheck::push(crate::calcheck::Rec::Correction { t: crate::calcheck::now(), element: crate::calcheck::Element::CameraTools, mm: by * 1000.0, deg });
                    }
                }
            }
        }
        if self.camera_resync_said.due(Duration::from_secs(5)) {
            let drift = self.camera_resync.drift(now);
            if let Some(line) = self.camera_resync.summary.take_line() {
                crate::overlay::vr_log::line(&format!("camera resync: {line}; VRChat's world {}, its poses taken as levelled {}, Smooth Movement as its poses show it {:?}, the copy {drift:?}", if self.camera_resync.world.is_some() { "learnt" } else { "not learnt" }, self.camera_resync.levelled(), self.camera_resync.smooth_seen)); // i18n: not shown (diagnostics)
            }
        }
        if marks_own { return frame; }
        done.extend(self.camera_resync.settle(now, &mut self.camera_reckon));
        // i18n: not shown (a record's fields)
        for what in &done {
            let (name, by, hand) = match *what {
                Resynced::Agreed => continue,
                Resynced::Learnt { residual_m, .. } => ("learnt", Some(residual_m), None),
                Resynced::Put { held, by_m } => ("put", Some(by_m), held),
                Resynced::Settled { by_m } => ("settled", Some(by_m), None),
                Resynced::WorldMoved => ("world_moved", None, None),
                Resynced::Silence => ("silence", None, None),
            };
            crate::flight::event(name, hand, by, None);
            self.camera_session.event(now, name, by, hand);
        }
        self.camera_session.world(now, self.camera_resync.world.as_ref());
        // The flight record: the first refused world, then each time as many again have been (a held camera refuses one per pose).
        let (refused, said) = (self.camera_resync.unlearnt, self.camera_resync_unlearnt_said);
        if refused > said && (said == 0 || refused >= said * 2) {
            self.camera_resync_unlearnt_said = refused;
            if let Some((why, by_m, places)) = self.camera_resync.unlearnt_last {
                crate::overlay::vr_log::line(&format!("camera resync: VRChat's world not learnt ({why}): it would have moved the copy {:.0} mm; the copy at {places} place(s) {:.0} cm apart; {refused} refused so far", by_m * 1000.0, crate::overlay::orbit::camera_reckon::PLACE_APART_M * 100.0)); // i18n: not shown (diagnostics)
            }
        }
        let mut moved = false;
        let mut tools_stay = false;
        for what in done {
            match what {
                Resynced::Agreed => {}
                Resynced::Learnt { offset, residual_m } => {
                    crate::overlay::vr_log::line(&format!("camera resync: VRChat's world learnt ({:.1} mm residual); the copy is {:?} mm from VRChat's panel in its frame", residual_m * 1000.0, offset.map(|v| (v * 1000.0).round()))); // i18n: not shown (diagnostics)
                    // The person's lining up for this avatar checked against VRChat's first learnt poses (batch 1227 D round 2): kept with it
                    // the first time, else whether it still holds; when not, the tools say so.
                    if self.camera_measuring.by_person && !self.camera_measuring.offset_checked {
                        use crate::overlay::orbit::camera_reckon::{Fits, OffsetCheck};
                        self.camera_measuring.offset_checked = true;
                        let mut fits = Fits::load();
                        let check = fits.check_offset(self.camera_measuring.avatar.as_deref(), self.camera_eye, offset);
                        match check {
                            OffsetCheck::Kept => {
                                fits.save();
                                self.camera_fits_seen = Fits::changed_since();
                            }
                            OffsetCheck::Moved(_) => self.camera_resync.doubt(),
                            OffsetCheck::Holds | OffsetCheck::Nothing => {}
                        }
                        crate::overlay::vr_log::line(&format!("camera resync: the lining up for this avatar against VRChat's first learnt poses: {check:?}")); // i18n: not shown (diagnostics)
                    }
                    if self.camera_resync.apply_learnt_offset(offset, self.camera_measuring.by_person) {
                        self.camera_reckon.shift(offset, None);
                        self.keep_measured_camera_fit();
                        moved = true;
                        tools_stay |= self.tools_corrected(&crate::overlay::orbit::camera_reckon::moved_by(offset));
                    } else if self.tools_drag.confirmed() {
                        self.save_tools();
                    }
                }
                Resynced::Put { held, by_m } => {
                    crate::overlay::vr_log::line(&format!("camera resync: put on VRChat's panel, {:.0} mm away, {}", by_m * 1000.0, match held { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" })); // i18n: not shown (diagnostics)
                    moved = true;
                }
                Resynced::Settled { by_m } => {
                    if by_m > 0.003 {
                        crate::overlay::vr_log::line(&format!("camera resync: settled on VRChat's panel, {:.1} mm away", by_m * 1000.0)); // i18n: not shown (diagnostics)
                    }
                    moved = true;
                }
                Resynced::WorldMoved => {}
                Resynced::Silence => {
                    crate::overlay::vr_log::line("camera resync: carried, and VRChat said nothing: its panel lies where it last said"); // i18n: not shown (diagnostics)
                    moved = true;
                }
            }
        }
        let now_frame = if moved { self.camera_reckon.where_now(hands) } else { frame };
        // A put of a centimetre or more slides over CAMERA_BLEND rather than jumping in one frame (batch 1201 G round 3): in a headset a
        // single-frame jump of something held is a pop the eye catches; a 50 ms slide reads as catching up, for 25 mm·ms more error.
        if moved && !tools_stay {
            if let (Some(before), Some(after)) = (frame, now_frame) {
                let by: [f32; 3] = std::array::from_fn(|i| before.m[i][3] - after.m[i][3]);
                if (by[0] * by[0] + by[1] * by[1] + by[2] * by[2]).sqrt() >= 0.01 {
                    self.camera_blend = Some((now, by));
                }
            }
        }
        let left = self.camera_blend.map(|(at, by)| (1.0 - now.saturating_duration_since(at).as_secs_f32() / CAMERA_BLEND.as_secs_f32(), by));
        match (now_frame, left) {
            (Some(mut f), Some((share, by))) if share > 0.0 => {
                for i in 0..3 {
                    f.m[i][3] += by[i] * share;
                }
                Some(f)
            }
            _ => {
                self.camera_blend = None;
                now_frame
            }
        }
    }

    /// The eyes' pictures are read for VRChat's panel from this opening (`panel_spot`), laid at `panel` by `fit` before the head at `head`. Whether
    /// they can be.
    fn start_spotter(&mut self, steamvr: &vr::Client, panel: Matrix34, head: &Matrix34, fit: &crate::overlay::orbit::camera_reckon::Fit) -> bool {
        use vr::compositor::Eye;
        let Ok(compositor) = steamvr.compositor() else { return false };
        let turn = crate::overlay::orbit::camera_reckon::turned_by(fit.turn_rad);
        let expected = panel_spot::Expected { frame: panel, unit: self.camera_reckon.unit(), faces: Some((space::position(head), turn)) };
        let ask = panel_spot::Ask {
            expected,
            eye_to_head: [steamvr.eye_to_head(Eye::Left), steamvr.eye_to_head(Eye::Right)],
            mirrors: [camera_track::Mirror::whole_eye(steamvr.projection_raw(Eye::Left)), camera_track::Mirror::whole_eye(steamvr.projection_raw(Eye::Right))],
            until: Instant::now() + panel_spot::READ_FOR,
        };
        self.camera_spot_seen = Default::default();
        self.camera_spotter = Some(panel_spot::Spotter::start(compositor.mirror_source(), steamvr.dxgi_adapter_index(), ask));
        true
    }

    /// Its thread stops; it is joined once finished (or at teardown).
    pub(super) fn retire_spotter(&mut self) {
        if let Some(spotter) = self.camera_spotter.take() {
            spotter.stop();
            self.camera_spotters_retired.push(spotter);
        }
    }

    /// The opening's readings of the eyes' pictures: two that agree put the tools on VRChat's panel, before they show or with a glide after, and
    /// are kept for this avatar's next openings.
    fn camera_spot_turn(&mut self) {
        let Some(spotter) = self.camera_spotter.as_ref() else { return };
        let finished = spotter.finished();
        let mut found = None;
        for reading in spotter.take() {
            if let Some(spot) = self.camera_spot_seen.take(reading.spot) {
                found = Some((spot, reading));
            }
        }
        let now = Instant::now();
        let opened = self.camera_measuring.opened;
        // A hand took it, or it is being lined up by hand: where it opened is no longer where it is.
        let moot = self.camera_lining || self.camera_reckon.taken_since_open() || self.camera_reckon.held_hand().is_some() || opened.is_none() || self.camera_measuring.measured;
        let since = opened.map_or(0, |at| now.saturating_duration_since(at).as_millis());
        if let Some((spot, reading)) = found.filter(|_| !moot) {
            if let Some((before, fit)) = self.camera_reckon.found_where_opened(&spot.frame) {
                use crate::overlay::orbit::camera_reposition as rp;
                self.camera_resync.shifted();
                self.camera_measuring.outline_placed();
                if self.camera_measuring.shown_once {
                    if let Some(over) = rp::correction_glide(rp::seen_mrad(&before, &spot.frame, 0.45)) {
                        self.camera_reposition_ease = Some((now, crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&spot.frame), &before), over));
                    }
                }
                crate::overlay::vr_log::line(&format!("camera opening: VRChat's panel seen {:.0} mm and {:.1}° from where the opening was laid, {since} ms after it ({} pictures read, {:.0} ms to read and {:.0} ms to find the last, {:.1} px, support {}); the tools {}", rp::apart_m(&before, &spot.frame) * 1000.0, rp::turned_deg(&before, &spot.frame), self.camera_spot_seen.looks, reading.ms[0], reading.ms[1], spot.rms_px, spot.support, if self.camera_measuring.shown_once { "glide there" } else { "show there" })); // i18n: not shown (diagnostics)
                if fit.is_some() {
                    Self::save_camera_fit(self.camera_measuring.avatar.as_deref(), fit, false);
                }
                self.tools_corrected(&crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&before), &spot.frame));
            }
            self.retire_spotter();
        } else if moot || finished {
            if !moot {
                crate::overlay::vr_log::line(&format!("camera opening: VRChat's panel not seen in {} pictures over {since} ms ({:?}): the tools stay where the opening was laid", self.camera_spot_seen.looks, self.camera_spot_seen.refused)); // i18n: not shown (diagnostics)
            }
            self.camera_measuring.awaiting_spot = false;
            self.retire_spotter();
        }
    }

    /// Each new sighting with both eyes measures how far VRChat's panel is from where the reckoning has it, lying or held (batch 1129 J); two that
    /// agree correct it, and the opening they imply is kept for the next openings of the avatar worn. Not while the person lines it up; over what
    /// the person lined up only compared (round 2: theirs wins until they reset it), and an opening where it is off is counted for Settings.
    pub(super) fn camera_measure(&mut self) {
        let Some(seen) = self.camera_stereo_sighting.take() else { return };
        let m = &self.camera_measuring;
        if self.camera_reckon.marks_control || !m.reads_outline(seen.at, self.camera_lining, self.camera_resync.on_marks()) {
            return;
        }
        if m.by_person {
            let counted = m.disagreement_counted;
            if let Ok(Some(offset)) = self.camera_measuring.correcting.observe(&mut self.camera_reckon, &seen) {
                let by = offset.by.iter().map(|v| v * v).sum::<f32>().sqrt();
                if by > crate::overlay::orbit::camera_reckon::DISAGREE_M && !counted {
                    use crate::overlay::orbit::camera_reckon::Fits;
                    self.camera_measuring.disagreement_counted = true;
                    let mut fits = Fits::load();
                    fits.disagreed(self.camera_measuring.avatar.as_deref(), by);
                    fits.save();
                    crate::overlay::vr_log::line(&format!("camera reckon: the picture sees VRChat's panel {:.0} mm from the person's lining up; theirs is kept", by * 1000.0)); // i18n: not shown (diagnostics)
                }
            }
            return;
        }
        let laid = self.camera_reckon.lying();
        match self.camera_measuring.correcting.sighting(&mut self.camera_reckon, &seen) {
            Err(why) => {
                if self.camera_reckon_logged.due(Duration::from_millis(500)) {
                    crate::overlay::vr_log::line(&format!("camera reckon: a sighting left aside: {why}")); // i18n: not shown (diagnostics)
                }
            }
            Ok(None) => {}
            Ok(Some(offset)) => {
                crate::overlay::vr_log::line(&format!("camera reckon: corrected by the picture: {:?} mm (its right, up, towards the eyes), {:.3} m wide; held {:?}, lying before {:?}", offset.by.map(|v| (v * 1000.0).round()), offset.width_m, self.camera_reckon.held_hand(), laid.is_some())); // i18n: not shown (diagnostics)
                self.camera_measuring.outline_placed();
                // Shown since the opening's first frame (batch 1227): a lying panel's correction glides as the marks' does.
                if let (Some(before), Some(after)) = (laid, self.camera_reckon.lying()) {
                    use crate::overlay::orbit::camera_reposition as rp;
                    if let Some(over) = rp::correction_glide(rp::seen_mrad(&before, &after, 0.5)) {
                        self.camera_reposition_ease = Some((Instant::now(), crate::overlay::orbit::camera_reckon::then(&crate::overlay::orbit::camera_reckon::undone(&after), &before), over));
                    }
                }
                self.keep_measured_camera_fit();
                self.tools_corrected(&crate::overlay::orbit::camera_reckon::moved_by(offset.by));
            }
        }
    }

    /// VRChat's panel was found `by` from where it was believed. True where the tools stay: their person had already dragged them to where they
    /// want them (`tools_drag`), so nothing of ours glides.
    pub(super) fn tools_corrected(&mut self, by: &Matrix34) -> bool {
        let stay = self.tools_drag.corrected(by);
        if stay {
            self.camera_reposition_ease = None;
            self.camera_blend = None;
            crate::overlay::vr_log::line("camera tools: VRChat's panel found elsewhere; the tools stay where they were dragged"); // i18n: not shown (diagnostics)
            self.save_tools();
        }
        stay
    }

    /// Where the tools were dragged, kept for the avatar worn.
    pub(super) fn save_tools(&mut self) {
        use crate::overlay::orbit::camera_reckon::Fits;
        let mut fits = Fits::load();
        if self.tools_drag.keep(&mut fits) && fits.save() {
            self.camera_fits_seen = Fits::changed_since();
        }
    }

    /// The person reset their lining up (`forget`: from the tools; the window's Settings forgot it already): laid again by what was measured for
    /// the avatar worn (or the guess), at once, held or not.
    pub(super) fn reset_camera_line_up(&mut self, forget: bool, sandbox: bool) {
        use crate::overlay::orbit::camera_reckon::Fits;
        let mut fits = Fits::load();
        if forget && fits.forget_person(self.camera_measuring.avatar.as_deref()) {
            fits.save();
        }
        if self.tools_drag.forget(orbiters_core::settings::CameraToolsOn::Camera) {
            self.save_tools();
            fits = Fits::load();
        }
        let m = &self.camera_measuring;
        let fit = fits.measured_for(m.avatar.as_deref()).map_or(guess_fit(sandbox), |(fit, _)| fit);
        if let (Some(head), Some(wrist)) = (m.head, m.wrist) {
            self.camera_reckon.relay(fit.opening(&head, &wrist), fit);
        }
        self.camera_measuring.by_person = false;
        self.camera_measuring.disagreement_counted = false;
        self.camera_measuring.correcting = Default::default();
        crate::overlay::vr_log::line(&format!("camera reckon: the person's lining up reset; laid by {fit:?}")); // i18n: not shown (diagnostics)
    }

    /// What the window's Settings asked through the fits' file, read again only when it changed: a lining up to begin here, or the person's
    /// lining up forgotten there.
    pub(super) fn camera_window_asked(&mut self, sandbox: bool) {
        use crate::overlay::orbit::camera_reckon::Fits;
        let changed = Fits::changed_since();
        if changed == self.camera_fits_seen {
            return;
        }
        self.camera_fits_seen = changed;
        let mut fits = Fits::load();
        if fits.line_up_asked {
            fits.line_up_asked = false;
            fits.save();
            self.camera_fits_seen = Fits::changed_since();
            self.panels.start_line_up();
            crate::overlay::vr_log::line("camera reckon: lining up asked from the window"); // i18n: not shown (diagnostics)
        }
        let avatar = self.camera_measuring.avatar.clone();
        if self.camera_measuring.by_person && avatar.as_deref().is_some_and(|id| !fits.people.contains_key(id)) {
            self.reset_camera_line_up(false, sandbox);
        }
    }

    /// Keep the fit measured from the camera picture for this avatar's next openings.
    pub(super) fn keep_measured_camera_fit(&mut self) -> crate::overlay::orbit::panels::LineUpResult {
        let candidate = match self.camera_reckon.line_up_candidate() {
            Ok(candidate) => candidate,
            Err(reason) => {
                crate::overlay::vr_log::line(&format!("camera reckon: {reason:?}, adjustment {:?}", self.camera_reckon.adjustment())); // i18n: not shown (diagnostics)
                return reason;
            }
        };
        Self::save_camera_fit(self.camera_measuring.avatar.as_deref(), candidate, false)
    }

    pub(super) fn save_camera_fit(avatar: Option<&str>, candidate: Option<crate::overlay::orbit::camera_reckon::Fit>, by_person: bool) -> crate::overlay::orbit::panels::LineUpResult {
        use crate::overlay::orbit::{camera_reckon::Fits, panels::LineUpResult};
        let Some(mut fit) = candidate else { return LineUpResult::ThisOpeningOnly };
        if by_person && avatar.is_none() {
            return LineUpResult::ThisOpeningOnly;
        }
        fit.by_person = by_person;
        let mut fits = Fits::load();
        fits.keep(avatar, fit);
        if !fits.save() {
            return LineUpResult::NotSavedWriteFailed;
        }
        crate::overlay::vr_log::line(&format!("camera reckon: kept for {avatar:?}: {fit:?}")); // i18n: not shown (diagnostics)
        LineUpResult::Saved
    }

    /// Where VRChat's camera panel is now, while it is being watched and was seen.
    /// `truth`: only the sandbox's ground truth for the reckoning (the person did not turn the picture on): every look searches the picture
    /// afresh, guided by nothing this tracking believes, so a wrong belief of its own cannot keep it from finding the panel again.
    pub(super) fn camera_turn(&mut self, steamvr: &vr::Client, actions: &Actions, input_read: bool, prediction: f32, now: Instant, dt: f32, truth: bool) -> Option<Plane> {
        let watch = self.camera_watch.as_ref()?;
        let sampled=Instant::now();
        let mut poses = [Pose::default(); MAX_DEVICES];
        steamvr.predicted_poses(Universe::Standing, prediction, &mut poses);
        let device = |role| steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid).map(|d| (d,poses[d as usize].device_to_absolute));
        let hand_devices=[device(ControllerRole::LeftHand),device(ControllerRole::RightHand)];
        let hands=hand_devices.map(|hand|hand.map(|(_,pose)|pose));
        // Opening is a state signal, not a panel transform. Never submit a cached
        // or head-relative guess while waiting for an actual camera observation.
        if poses[0].pose_is_valid {
            // Where the head will be `prediction` from now, which is when this pose is for.
            self.camera_heads.push_back((sampled + Duration::from_secs_f32(prediction.max(0.0)), poses[0].device_to_absolute,hands));
            while self.camera_heads.len() > 180 {
                self.camera_heads.pop_front();
            }
        }
        let raw_grips=if input_read {actions.grab_states(steamvr)} else {[None;2]};
        let observed_grips=self.camera_follow.grip_samples(raw_grips);
        if let Some((baseline,size,mirror,eye))=self.camera_exclusion.first() {
            self.camera_follow.begin_image_grab(baseline,*size,*mirror,eye,hands,observed_grips);
        }
        let scene_hands=self.camera_follow.scene_age().and_then(|age| {
            let at=(sampled+Duration::from_secs_f32(prediction.max(0.0))).checked_sub(Duration::from_secs_f32(age))?;
            self.camera_heads.iter().min_by_key(|(t, ..)|if *t>at {*t-at} else {at-*t}).map(|(_,_,h)|*h)
        }).unwrap_or(hands);
        let scene_hands=std::array::from_fn(|i|hands[i].and(scene_hands[i]));
        let hint=self.camera_exclusion.first().and_then(|(_,size,mirror,_)|poses[0].pose_is_valid.then(|| self.camera_follow.search_hint(*size,*mirror,&space::compose(&poses[0].device_to_absolute,&steamvr.eye_to_head(vr::compositor::Eye::Left)),scene_hands)).flatten());
        // Our Record tile, as seen in the eye, times the compositor (camera_track's clock). Batch 1206: in a headset it is behind the timer's "…"
        // (not in Enzo's drawing), so the clock is only read while a Record tile shows; without it the follow pairs looks with the hands now.
        let record_up=self.panels.all().any(|p| p.zone==Zone::CameraRecord && p.shown);
        let record_hint=self.camera_follow.panel_in_hands(scene_hands).filter(|_| record_up).and_then(|(frame,unit)| {
            let mut placed=zones::in_units(Zone::CameraRecord);
            if self.camera_side==camera_track::Side::Right {placed=placed.mirrored();}
            camera_column_out(std::slice::from_mut(&mut placed),self.camera_clearance,self.camera_side==camera_track::Side::Right,false);
            let quad=Plane{frame,unit}.camera_quad(&placed);
            let eye=space::compose(&poses[0].device_to_absolute,&steamvr.eye_to_head(vr::compositor::Eye::Left));
            let inverse=space::inverse(&eye);
            let v=space::compose(&inverse,&quad.transform);
            if v.m[2][3]>=-0.0001{return None;}
            let mirror=camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Left));
            let size=self.camera_exclusion.first()?.1;
            let tangent=[v.m[0][3]/-v.m[2][3],-v.m[1][3]/-v.m[2][3]];
            let pixel=std::array::from_fn(|i|(tangent[i]-mirror.from[i])/mirror.spans[i]*size[i]);
            let radius=(quad.width/-v.m[2][3]/mirror.spans[0]*size[0]*1.5).max(32.);
            Some((pixel,radius))
        });
        if truth { watch.guide(None,None); } else { watch.guide(hint,record_hint); }
        let taken=watch.take();
        if taken.is_some_and(|seen|seen.at<self.camera_epoch) { self.camera_verdicts.before_reset+=1; }
        if let Some(seen) = taken.filter(|seen|seen.at>=self.camera_epoch) {
            let age = if seen.source == Source::Eye { self.tune.camera_eye_age_ms } else { self.tune.camera_window_age_ms };
            let then = seen.at.checked_sub(Duration::from_secs_f32(age.max(0.0) / 1000.0)).unwrap_or(seen.at);
            let sample = self.camera_heads.iter().min_by_key(|(at, ..)| if *at > then { *at - then } else { then - *at }).map(|(_, h,hands)| (*h,*hands));
            if sample.is_none() { self.camera_verdicts.no_head+=1; }
            if let Some((head,captured_hands)) = sample {
                let eye_on_head = steamvr.eye_to_head(vr::compositor::Eye::Left);
                let raw = steamvr.projection_raw(vr::compositor::Eye::Left);
                let whole = camera_track::Mirror::whole_eye(raw);
                let mirror = match seen.source {
                    Source::Eye => whole,
                    Source::Window => camera_track::Mirror::window(raw, seen.size[0] / seen.size[1].max(1.0), self.tune.camera_window_share, self.tune.camera_window_moved),
                };
                // On the side with room in the eye's whole view, a little within it.
                let tangent_of = |u: [f32; 2]| {
                    let p = seen.found.at(u);
                    mirror.tangent(p[0] / seen.size[0], p[1] / seen.size[1])
                };
                let sides = camera_track::eye_sides(raw);
                let within = (sides[1] - sides[0]) * CAMERA_VIEW_MARGIN;
                let mut side=self.camera_side;
                if self.camera_seen.is_none() {
                    side = camera_track::side_with_room(tangent_of, [sides[0] + within, sides[1] - within, sides[2], sides[3]], side);
                }
                if !camera_track::side_projects(&seen.found,side) {
                    side = if side == camera_track::Side::Left { camera_track::Side::Right } else { camera_track::Side::Left };
                }
                let image_eye=space::compose(&head,&eye_on_head);
                let samples:Vec<_>=self.camera_heads.iter().filter_map(|(at,_,hands)|seen.at.checked_duration_since(*at).filter(|age|*age<=Duration::from_millis(200)).map(|age|(age.as_secs_f32(),*hands))).collect();
                if let Some(record)=seen.record {let still=self.camera_follow.record_still(&samples);self.camera_follow.calibrate_record(record,seen.size,mirror,&image_eye,captured_hands,still);}
                let matching=self.camera_follow.match_image_hands(&seen.found,seen.size,mirror,&image_eye,&samples);
                let captured_hands=matching.map(|(_,hands)|hands).unwrap_or(captured_hands);
                if let Some((age,record))=matching.map(|(age,_)|age).zip(seen.record) {
                    self.camera_follow.composited_clock(age,seen.found.x,record,seen.size,mirror,&image_eye,&samples,seen.at);
                }
                // Once a second: thirty lines a second rotated vr-test.log within a minute and lost the sandbox's evidence (camera3/m3).
                if crate::steamvr_start::sandbox_test_app() && self.camera_clock_logged.due(Duration::from_secs(1)) {
                    crate::overlay::vr_log::line(&format!("camera compositor clock: ns={}, record {:?}, native_age {:?}, calibrated {}, delay {:?}",orbiters_core::clock::now_ns(),seen.record,matching.map(|(age,_)|age),self.camera_follow.record_ready(),self.camera_follow.scene_age())); // i18n: not shown (sandbox diagnostics)
                }
                if let Some(hand)=self.camera_follow.observe_image_grab(&seen.found,seen.size,mirror,&space::compose(&head,&eye_on_head),captured_hands,observed_grips) {
                    crate::overlay::vr_log::line(&format!("camera grab verified by projected glyph motion: hand {hand}")); // i18n: not shown (diagnostics)
                }
                let _ = whole;
                let right_mirror=camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Right));
                let right_on_head=steamvr.eye_to_head(vr::compositor::Eye::Right);
                let left_view=camera_track::EyeView{found:seen.found,size:seen.size,mirror,on_head:eye_on_head};
                let right_view=seen.right.map(|right|camera_track::EyeView{found:right.found,size:right.size,mirror:right_mirror,on_head:right_on_head});
                let verdict=camera_track::accept_sighting(&left_view,right_view.as_ref(),&head,self.camera_measured_width,self.tune.camera_panel_m,side);
                self.camera_verdicts.verdict(&verdict,seen.found.perspective.is_some());
                if let Ok(accepted) = verdict.accepted {
                let (frame,unit,stereo)=(accepted.frame,accepted.unit,accepted.stereo_rms);
                self.camera_side=accepted.side;
                if accepted.width_from==camera_track::WidthFrom::Stereo {
                    self.camera_measured_width=Some(unit*camera_track::PANEL_SIZE[0]);
                    self.camera_stereo_at=Some(seen.at);
                }
                let gap = accepted.clearance*unit;
                self.camera_clearance=accepted.clearance;
                let depth=-(0..3).map(|i| head.m[i][2]*(frame.m[i][3]-head.m[i][3])).sum::<f32>();
                if self.camera_looks==0 || self.camera_pose_logged.due(Duration::from_secs(1)) {
                    crate::overlay::vr_log::line(&format!("camera pose: ns={}, captured {:?}, accepted {:?}, depth {}, side {:?}, unit {}, gap {}, width from {:?}, stereo_rms {:?}, stereo not used because {:?}, measured_width {:?}, pose {:?}, landmarks {:?}", orbiters_core::clock::now_ns(), seen.at, now, depth, self.camera_side, unit, gap, accepted.width_from, stereo, verdict.stereo, self.camera_measured_width, frame, seen.found)); // i18n: not shown (diagnostics)
                }
                self.camera_exclusion = vec![(seen.found, seen.size, mirror, space::compose(&head,&eye_on_head))];
                if let Some(right) = seen.right.filter(|_|accepted.width_from==camera_track::WidthFrom::Stereo) { self.camera_exclusion.push((right.found, right.size, camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Right)), space::compose(&head,&steamvr.eye_to_head(vr::compositor::Eye::Right)))); }
                let adopted=if self.camera_looks<=CAMERA_LOOKS_TO_SHOW {
                    self.camera_follow.attach(frame,unit); true
                } else { self.camera_follow.seen_in_hands(frame,unit,captured_hands) };
                self.camera_panel_seen_ns = Some(orbiters_core::clock::now_ns());
                self.camera_seen = Some(now);
                self.camera_sighting = Some((seen.at, frame));
                if accepted.width_from == camera_track::WidthFrom::Stereo {
                    // With the hands as they were when the picture was made: a panel held is compared with the hand then, not now.
                    let still = self.camera_reckon.held_hand().is_none_or(|hand| hand_still(&self.camera_heads, then, hand));
                    self.camera_stereo_sighting = Some(crate::overlay::orbit::camera_reckon::Sighting { at: then, frame, width_m: unit * camera_track::PANEL_SIZE[0], hands: captured_hands, still });
                }

                if self.camera_stereo_recent() {
                    if let Some(hand)=self.camera_follow.observe_grab(frame,unit,captured_hands,observed_grips) {
                        crate::overlay::vr_log::line(&format!("camera grab verified by rigid motion: hand {hand}, grips {observed_grips:?}")); // i18n: not shown (diagnostics)
                    }
                }
                if adopted {
                    self.camera_looks = self.camera_looks.saturating_add(1);
                    self.camera_reopen.remember(frame,unit,self.camera_side,self.camera_clearance,&head,hand_devices,self.camera_follow.held_hand());
                }
                }
            }
        }
        // What tracking knows, and what grabs it. Only while it shows: a grip means nothing to it otherwise.

        // A grip near a viewfinder is not VRChat's grab acknowledgement. Only
        // observed rigid motion binds a hand; thereafter raw grips release it.
        let grips = if self.camera_follow.is_held() { observed_grips } else { [false; 2] };
        let was_held=self.camera_follow.held_hand();
        let scene_hands=self.camera_follow.scene_age().and_then(|age| {
            let at=(sampled+Duration::from_secs_f32(prediction.max(0.0))).checked_sub(Duration::from_secs_f32(age))?;
            self.camera_heads.iter().min_by_key(|(t, ..)|if *t>at {*t-at} else {at-*t}).map(|(_,_,h)|*h)
        }).unwrap_or(hands);
        let scene_hands=std::array::from_fn(|i|hands[i].and(scene_hands[i]));
        let mut placed = self.camera_follow.step(dt, scene_hands, grips, [None;2]);
        if was_held!=self.camera_follow.held_hand() {
            crate::overlay::vr_log::line(&format!("camera hold changed: {:?} to {:?}, input_read {}, raw {:?}, hands valid {:?}",was_held,self.camera_follow.held_hand(),input_read,raw_grips,hands.map(|h|h.is_some()))); // i18n: not shown (diagnostics)
        }
        if let Some(said)=self.camera_verdicts.line() { crate::overlay::vr_log::line(&said); }
        if self.camera_input_logged.due(Duration::from_secs(1)) {
            crate::overlay::vr_log::line(&format!("camera follow: held {:?}, input_read {}, raw {:?}, grips {:?}, looks {}, measured {}, scene_delay {:?}, update_age_ms {}, placed {:?}",self.camera_follow.held_hand(),input_read,raw_grips,grips,self.camera_looks,self.camera_scale_measured(),self.camera_follow.scene_age(),sampled.saturating_duration_since(now).as_secs_f32()*1000.,placed)); // i18n: not shown (diagnostics)
        }
        // While a hand has it, it is known, seen or not.
        if self.camera_follow.is_held() {
            self.camera_seen = Some(now);
        }
        // A dropped camera remains at its measured Standing pose. An image miss
        // is not a camera-close event. OSC open/closed and tracking/world epoch
        // changes retire the attachment; images refine it rather than gate it.
        // Validate unheld display against the observed eyes. A verified holding
        // hand propagates the measured plane; old eye coordinates cannot guard
        // that new position against the panel's previous position.
        if !self.camera_follow.is_held() && !self.camera_exclusion.is_empty() {
            let clear = |frame: &Matrix34, unit| {
                if self.camera_exclusion.len()==2 { camera_track::binocular_clear(&self.camera_exclusion,frame,unit,self.camera_side,self.camera_clearance) }
                else { self.camera_exclusion.iter().all(|(found,size,mirror,eye)|camera_track::column_clear(found,*size,mirror,eye,frame,unit,self.camera_side,self.camera_clearance)) }
            };
            placed = self.camera_follow.safe_display(placed, clear);
        }
        if let Some((frame,unit))=placed.filter(|_|self.camera_panel_seen_ns.is_some() && self.camera_follow.settled() && poses[0].pose_is_valid) {
            self.camera_reopen.remember(frame,unit,self.camera_side,self.camera_clearance,&poses[0].device_to_absolute,hand_devices,self.camera_follow.held_hand());
        }
        if self.camera_search.active(now) && !self.camera_search.confirm(now, self.camera_stereo_at, self.camera_follow.settled()) {
            return None;
        }
        if self.camera_looks < CAMERA_LOOKS_TO_SHOW {
            return None;
        }
        placed.map(|(frame, unit)| {
            self.camera_follow.record_submission(frame,unit,Instant::now());
            publish_camera_panel(&frame, unit);
            Plane { frame, unit }
        })
    }
}

/// How far back the history check's first ask is: a moment SteamVR keeps samples on both sides of.
pub(super) const HISTORY_SAID_BACK_MS: u64 = 20;

/// How long a put of the copy of a centimetre or more slides in (`camera_resync_turn`).
pub(super) const CAMERA_BLEND: Duration = Duration::from_millis(50);

impl OrbitVr {
    /// The calibration check's record of this turn's camera tools (`calcheck`): which path placed them, or why they are hidden, and
    /// the transform; the plane is kept for the check's fiducials and looks.
    fn calcheck_camera(&self, last: Option<vr::Matrix34>, stepped: Option<vr::Matrix34>, resynced: Option<vr::Matrix34>, shown: Option<vr::Matrix34>, unreadable: bool) {
        use crate::calcheck::{CodePath, Element, Hidden};
        let unit = self.camera_reckon.unit();
        let (path, hidden) = match (shown, last) {
            (None, None) => (CodePath::Hidden, Hidden::NotOpen),
            (None, Some(_)) if unreadable => (CodePath::Hidden, Hidden::Unreadable),
            (None, Some(_)) => (CodePath::Hidden, Hidden::AwaitingMarks),
            (Some(_), _) => {
                let easing = self.camera_reposition_ease.is_some_and(|(from, _, length)| from.elapsed() < length);
                let path = if easing {
                    CodePath::EasedCorrection
                } else if resynced.map(|m| m.m) != last.map(|m| m.m) {
                    CodePath::MarksSolve
                } else if stepped.map(|m| m.m) != resynced.map(|m| m.m) {
                    CodePath::OscResync
                } else if (self.camera_reckon.pending_anchor().is_some() && !self.camera_reckon.optimistic) || self.camera_reposition.frozen().is_some() {
                    // Batch 1227: with the optimistic carry a take still under proof is carried, not pinned (`ORBITERS_CAMERA_CARRY=turn`
                    // keeps the pin).
                    CodePath::PinnedPending
                } else if self.camera_reckon.held_hand().is_some() {
                    // Held: the held twin's Device, Frame and TurnPrediction paths (`held twin:` lines say which).
                    CodePath::DeviceCarry
                } else {
                    CodePath::BehaviourCopy
                };
                (path, Hidden::No)
            }
        };
        crate::calcheck::placed(Element::CameraTools, 0, path, hidden, shown, unit);
        let guided = self.panels.facts.camera.framing.is_active();
        crate::calcheck::set_plane(shown.map(|frame| crate::calcheck::Plane { frame, unit, guided }));
    }
}
