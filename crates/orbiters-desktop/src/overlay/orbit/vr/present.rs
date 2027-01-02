//! SteamVR overlay handle allocation, pointer routing, state diffing (`Sent`/`Tell`), and sheet compositing.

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
#[allow(unused_imports)]
use crate::overlay::orbit::zones::{self, Around, Placed, Zone};
#[allow(unused_imports)]
use crate::overlay::orbit::Panels;
use crate::overlay::room::DRAWN;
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

pub(super) fn guess_fit(sandbox: bool) -> crate::overlay::orbit::camera_reckon::Fit {
    if sandbox { crate::overlay::orbit::camera_reckon::Fit::SANDBOX } else { crate::overlay::orbit::camera_reckon::Fit::HEADSET }
}

/// Which hands' triggers read from the set that takes them this turn: the set SteamVR acknowledged (`acknowledged`), but if this turn's input
/// update failed, the hands asked to be taken (`asked`), as nightly.10 read them. A failed update says nothing of the trigger: read as not
/// taken, a hand held on a Quick Menu slider fell back to its unblocked level (false under the binding that takes it), which committed the
/// slider while still held, and the next good read was a second press (Astra, camera-layout-8 2; 6b40321b). The read itself keeps its last
/// state for a while when it cannot be made (`actions::trigger_reading`).
pub(super) fn trigger_read_from(input_read: bool, acknowledged: [bool; 2], asked: [bool; 2]) -> [bool; 2] {
    if input_read { acknowledged } else { asked }
}

/// Where a press on the corners while lining up resizes: near a corner (in the panel's units from its middle, y down), the opposite corner, which
/// stays; elsewhere nothing (the press moves them all).
pub(super) fn line_up_corner(spot: [f32; 2]) -> Option<[f32; 2]> {
    let corner = [zones::CAMERA_HALF[0] + zones::CAMERA_SCAN_OUT, zones::CAMERA_HALF[1] + zones::CAMERA_SCAN_OUT];
    [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
        .into_iter()
        .map(|(x, y): (f32, f32)| [x * corner[0], y * corner[1]])
        .find(|c| (spot[0] - c[0]).hypot(spot[1] - c[1]) <= crate::overlay::orbit::camera_reckon::LINE_UP_CORNER)
        .map(|c| [-c[0], -c[1]])
}

/// Whether `hand` moved less than [`crate::overlay::orbit::camera_reckon::STILL_M`] and [`crate::overlay::orbit::camera_reckon::STILL_DEG`] over the
/// [`crate::overlay::orbit::camera_reckon::STILL_OVER`] up to `at`, as the poses kept each turn say (with none kept then, it is not known still).
pub(super) fn hand_still(heads: &std::collections::VecDeque<(Instant, Matrix34, [Option<Matrix34>; 2])>, at: Instant, hand: usize) -> bool {
    use crate::overlay::orbit::camera_reckon::{STILL_DEG, STILL_M, STILL_OVER};
    let from = at.checked_sub(STILL_OVER).unwrap_or(at);
    let poses: Vec<Matrix34> = heads.iter().filter(|(t, ..)| *t >= from && *t <= at + Duration::from_millis(15)).filter_map(|(_, _, hands)| hands[hand]).collect();
    let Some(last) = poses.last() else { return false };
    poses.iter().all(|pose| {
        let moved = space::length(space::sub(space::position(pose), space::position(last)));
        let trace: f32 = (0..3).map(|c| space::dot(space::axis(pose, c), space::axis(last, c))).sum();
        moved <= STILL_M && ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() <= STILL_DEG
    }) && poses.len() >= 2
}

/// A part's overlay, made the first time it shows. Its order is said to SteamVR and read back into the VR test log: Enzo's IMG2 had a pane of order 0 drawn over the
/// sheet's head (15) and page (16), which only an order by distance does, and the log says what SteamVR took.
/// One SteamVR refused (its slots all taken: `overlay::slots`) is not kept as 0 for good, as it was: it is asked for again a moment later.
/// `short`: set when SteamVR said its slots are all taken (the caller then makes room: [`make_room`]).
pub(super) fn part_handle(handles: &mut HashMap<Zone, vr::OverlayHandle>, refused: &mut HashMap<Zone, Instant>, overlay: &vr::Overlay, key: &str, zone: Zone, short: &mut bool) -> vr::OverlayHandle {
    match part_made(handles, refused, overlay, key, zone, Instant::now()) {
        Ok((made, true)) => {
            let _ = overlay.set_flag(made, vr::overlay_flag::IS_PREMULTIPLIED, true);
            let order = SORT_ORDER + u32::from(zone == Zone::Takeover);
            let said = overlay.set_sort_order(made, order);
            crate::overlay::vr_log::line(&format!("overlay {zone:?}: handle {made} sort order {order} set {said:?} read back {:?}", overlay.sort_order(made))); // i18n: not shown (a log's line)
            made
        }
        Ok((made, false)) => made,
        Err(Some(code)) => {
            *short |= code == crate::overlay::slots::LIMIT_EXCEEDED;
            crate::overlay::vr_log::line(&format!("overlay {zone:?}: SteamVR refused it (overlay error {code}); asked again in a moment")); // i18n: not shown (a log's line)
            0
        }
        Err(None) => 0,
    }
}

/// How long a part SteamVR refused waits before it is asked for again.
pub(super) const REFUSED_WAITS: Duration = Duration::from_secs(1);

/// `zone`'s overlay, and whether it was made now; or SteamVR's refusal (`None`: refused a moment ago, not asked again yet).
pub(super) fn part_made(
    handles: &mut HashMap<Zone, vr::OverlayHandle>, refused: &mut HashMap<Zone, Instant>, slots: &dyn crate::overlay::slots::Slots, key: &str, zone: Zone, now: Instant,
) -> Result<(vr::OverlayHandle, bool), Option<i32>> {
    if let Some(h) = handles.get(&zone) {
        return Ok((*h, false));
    }
    if refused.get(&zone).is_some_and(|t| now.saturating_duration_since(*t) < REFUSED_WAITS) {
        return Err(None);
    }
    match crate::overlay::slots::create(slots, &format!("{key}.{zone:?}"), &format!("Orbiters {zone:?}")) { // i18n: not shown (an overlay's name in SteamVR)
        Ok(made) => {
            refused.remove(&zone);
            handles.insert(zone, made);
            Ok((made, true))
        }
        Err(code) => {
            refused.insert(zone, now);
            Err(Some(code))
        }
    }
}

/// SteamVR's slots were all taken when a part that is up asked for one (Enzo, 2026-12-03: the camera's tools never showed, the pointer
/// stopping on buttons that were not there, until N4N0 was restarted; his log had 372 refusals, error 13, while 22 parts of ours, the wheel's,
/// the bloom's, the Quick Menu's, kept their slots hidden). The parts neither up nor seen give theirs back at once, and the refused ones ask
/// again next turn, not a second later. Returns the overlays to let go.
pub(super) fn make_room(handles: &mut HashMap<Zone, vr::OverlayHandle>, refused: &mut HashMap<Zone, Instant>, up: &[Zone], visible: impl Fn(vr::OverlayHandle) -> bool) -> Vec<vr::OverlayHandle> {
    let gone = hidden_parts(handles, up, visible);
    if !gone.is_empty() {
        refused.clear();
    }
    gone
}

/// Whether SteamVR has an overlay to show part `zone` on (a page shows on its sheet's back). A part refused one is not seen, so no laser
/// stops on it (Enzo, 2026-12-03: the pointer hit the camera's buttons, which were not there).
pub(super) fn has_overlay(handles: &HashMap<Zone, vr::OverlayHandle>, zone: Zone) -> bool {
    handles.contains_key(&zone) || (zone == Zone::Takeover && handles.contains_key(&Zone::SheetBack))
}

/// The parts whose overlays are neither up (`up`) nor seen: taken out of `handles`, to be let go. Each is made again when it next shows, and
/// a part that comes back is painted whole (`Panel::wake`, a new part), so nothing shows blank.
pub(super) fn hidden_parts(handles: &mut HashMap<Zone, vr::OverlayHandle>, up: &[Zone], visible: impl Fn(vr::OverlayHandle) -> bool) -> Vec<vr::OverlayHandle> {
    let zones: Vec<Zone> = handles.iter().filter(|(zone, h)| !up.contains(zone) && !visible(**h)).map(|(zone, _)| *zone).collect();
    zones.iter().filter_map(|zone| handles.remove(zone)).collect()
}

/// What the pointer's routing keeps from turn to turn ([`route_pointer`]).
pub(super) struct PointerState<'a> {
    pub(super) camera_triggers: &'a mut [crate::overlay::orbit::block::CameraTrigger; 2],
    pub(super) block: &'a mut crate::overlay::orbit::block::Block,
    /// Each hand's press a panel other than the camera's took, until that hand's own read says it let go.
    pub(super) panel_press: &'a mut [bool; 2],
    pub(super) active: Option<usize>,
    pub(super) trigger_was: [bool; 2],
}

/// What [`route_pointer`] decided this turn.
pub(super) struct PointerTurn {
    pub(super) blocked: [bool; 2],
    pub(super) press_allowed: [bool; 2],
    /// Each hand's trigger last turn, as this turn's press and let-go edges are read from.
    pub(super) was: [bool; 2],
    pub(super) active: Option<usize>,
    pub(super) let_go: Option<usize>,
}

/// A press the pointer dispatched (`zone`: where it was): one off the camera's parts is that panel's until let go ([`route_pointer`]).
pub(super) fn note_press(panel_press: &mut [bool; 2], hand: usize, zone: Option<Zone>) {
    panel_press[hand] = zone.is_some_and(|zone| !Zone::CAMERA.contains(&zone));
}

/// One turn of the hands' triggers after the hits: the panels' block, the camera's own routing for hands near its parts
/// ([`crate::overlay::orbit::block::route_camera_triggers`]), and the pointer with its let-go. `triggers` comes in as the panels' read and goes out as the
/// press levels the pointer sees. `near_camera`: each hand's laser on a camera part (or its squeeze waiting).
///
/// A press a panel other than the camera's took stays that panel's until this hand's own read says let go: a laser held from it across a
/// camera part neither takes it into the camera's routing (which read it as the game's, dropped the block and let the pointer see a let-go on
/// leaving into empty space, committing a held Quick Menu slider early: Astra, camera-layout-8 verify A.2) nor drops its block.
///
/// `keys`: the hands the keyboard has ([`super::keyboard`]). Their triggers are taken from VRChat as on any part of ours, and are never the
/// menus' pointer: each types for itself, and the other goes on pointing.
pub(super) fn route_pointer(
    state: PointerState<'_>, on: [bool; 2], keys: [bool; 2], near_camera: [bool; 2], triggers: &mut [bool; 2], aim: impl Fn(usize) -> (bool, bool),
    active_block: [bool; 2], readings: [Option<crate::overlay::orbit::block::TriggerSample>; 2],
    update: impl FnMut([bool; 2]) -> [Option<crate::overlay::orbit::block::TriggerSample>; 2],
) -> PointerTurn {
    let PointerState { camera_triggers, block, panel_press, active, trigger_was } = state;
    for h in 0..2 {
        if !triggers[h] {
            panel_press[h] = false;
        }
    }
    let mut press_allowed = block.blocked();
    let camera_input: [bool; 2] = std::array::from_fn(|h| {
        !panel_press[h] && !keys[h] && (near_camera[h] || camera_triggers[h].held() || camera_triggers[h].reserved())
    });
    // A panel's press ends at that hand's up wherever it is read (Astra, camera-layout-9 verify 2): in this turn's sample, in a resample the
    // other hand's handover makes, or as a changed down under the same block (the up between went unread). Its release is delivered once, now,
    // and the camera's reader sees the up, so a dated down on its parts next is that hand's new press, not the panel's hold.
    let owned: [bool; 2] = std::array::from_fn(|h| panel_press[h] && triggers[h]);
    let mut ended: [Option<crate::overlay::orbit::block::TriggerSample>; 2] =
        std::array::from_fn(|h| readings[h].filter(|s| owned[h] && (!s.down || s.changed_after_block)));
    let mut update = update;
    let update = |wanted: [bool; 2]| {
        let read = update(wanted);
        for h in 0..2 {
            if let Some(s) = read[h].filter(|s| owned[h] && !s.down) {
                ended[h].get_or_insert(s);
            }
        }
        read
    };
    let mut blocked = block.step(std::array::from_fn(|h| HandNow { on_panel: on[h] || keys[h], trigger: triggers[h] }), true);
    if camera_input.contains(&true) {
        let edges = crate::overlay::orbit::block::route_camera_triggers(camera_triggers, camera_input, aim, active_block, &mut blocked, readings, update);
        for h in 0..2 {
            if camera_input[h] {
                (triggers[h], press_allowed[h]) = edges[h];
                block.set(h, blocked[h]);
            }
        }
    }
    for h in 0..2 {
        if let Some(seen) = ended[h] {
            triggers[h] = false;
            panel_press[h] = false;
            camera_triggers[h].read(false, Some(crate::overlay::orbit::block::TriggerSample { down: false, ..seen }));
        }
    }
    // A hand that lets go off every part is the pointer until its up is delivered, where it last was (OVERLAY-25: a slider stayed held). A
    // release and a new protected down can both be observed during a handover: the classified edge counts even if last turn ended held.
    let was: [bool; 2] = std::array::from_fn(|h| trigger_was[h] && !(camera_input[h] && press_allowed[h]));
    let pointing = std::array::from_fn(|h| triggers[h] && !keys[h] && !(camera_triggers[h].held() && !camera_triggers[h].captured()));
    let (active, let_go) = pointer_hand(active, on, pointing, std::array::from_fn(|h| was[h] && !keys[h]), press_allowed);
    PointerTurn { blocked, press_allowed, was, active, let_go }
}

/// The pointer's hand this turn from last turn's (`active`), which hands' lasers meet a part (`on`), their triggers now and
/// last turn; and the hand that was the pointer and lets go now off every part, whose up is delivered before another hand
/// takes the pointer (else its release was never seen, OVERLAY-25).
///
/// The other hand pulling its trigger on a part while the pointer's hand holds nothing takes the pointer, and its press is the
/// one delivered (OVL2-1: it was blocked from VRChat and given to nobody). `blocked`: the hands blocked before this turn, as a
/// press must have begun blocked. A hand mid-press is never left.
pub(super) fn pointer_hand(active: Option<usize>, on: [bool; 2], triggers: [bool; 2], was: [bool; 2], blocked: [bool; 2]) -> (Option<usize>, Option<usize>) {
    if active.is_none() {
        if let Some(hand) = [1, 0].into_iter().find(|&h| on[h] && triggers[h] && !was[h] && blocked[h]) {
            return (Some(hand), None);
        }
    }
    if let Some(a) = active.filter(|&a| !triggers[a]) {
        let b = 1 - a;
        if on[b] && triggers[b] && !was[b] && blocked[b] {
            return (Some(b), Some(a).filter(|&a| was[a]));
        }
    }
    if active.is_some_and(|h| on[h] || triggers[h]) {
        return (active, None);
    }
    let let_go = active.filter(|&h| was[h] && !triggers[h]);
    ([1, 0].into_iter().find(|&i| on[i]), let_go)
}

/// After handing the sheet's picture over: whether it is still not shown, the damage `changed` kept in `pending` when it was not.
pub(super) fn sheet_unshown_after(shown: bool, changed: [u32; 4], pending: &mut Option<[u32; 4]>) -> bool {
    if !shown {
        *pending = Some(pending.map_or(changed, |c| [c[0].min(changed[0]), c[1].min(changed[1]), c[2].max(changed[2]), c[3].max(changed[3])]));
    }
    !shown
}

/// Whether a laser on `zone` may point at and press it: not the sheet while its picture is not shown.
pub(super) fn sheet_pressable(zone: Zone, sheet_unshown: bool) -> bool {
    !(sheet_unshown && matches!(zone, Zone::SheetBack | Zone::Takeover | Zone::SheetPeek | Zone::SheetCorner))
}

/// Where the `i`-th part of this turn's snapshot goes, and its quad; `None` past the snapshot (never an index out of bounds).
pub(super) fn placed_at<'a>(quads: &'a [(Quad, Placed)], placing: &[Placing], i: usize) -> Option<(Matrix34, &'a Quad)> {
    let quad = &quads.get(i)?.0;
    let frame = match placing.get(i)? {
        Placing::At(m) => *m,
        Placing::Room => quad.transform,
    };
    Some((frame, quad))
}

/// Where the 3D capture shows small on the Worlds sheet's `hole`, from the parts as they were when `quads` and `placing` were
/// made (`zones`): `None` for a turn whose snapshot has no sheet page yet. A press that opened the sheet later in the same turn
/// made the page one part more than the snapshot, and indexing by the parts of now crashed the overlay (REL-2, 2026-11-13);
/// the next turn has the page.
pub(super) fn small_place_in(zones: &[Zone], quads: &[(Quad, Placed)], placing: &[Placing], hole: egui::Rect) -> Option<(Matrix34, f32)> {
    let i = zones.iter().position(|z| *z == Zone::Takeover)?;
    let (frame, quad) = placed_at(quads, placing, i)?;
    let (x, y) = ((hole.center().x / 1024.0 - 0.5) * quad.width, (0.5 - hole.center().y / 576.0) * quad.height);
    let there = Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, 0.0]] };
    Some((space::compose(&frame, &there), hole.width() / 1024.0 * quad.width / 2.0 * crate::overlay::worlds::SMALL_FILLS_HOLE))
}

/// The last value told to SteamVR for one property of one overlay, compared bit for bit: telling it the same again changes
/// nothing SteamVR shows, so it is not told (LIGHT-VR-5). A call SteamVR refused is told again next turn, as before.
#[derive(Clone, Copy, Debug)]
pub(super) struct Told<T>(pub(super) Option<T>);

impl<T> Default for Told<T> {
    fn default() -> Self {
        Told(None)
    }
}

/// Two values SteamVR would take as the same: equal bit for bit (0.0 and -0.0 differ, as two calls would).
pub(super) trait Same: Copy {
    fn same(&self, other: &Self) -> bool;
}

impl Same for f32 {
    fn same(&self, other: &Self) -> bool {
        self.to_bits() == other.to_bits()
    }
}

impl Same for bool {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

impl Same for Matrix34 {
    fn same(&self, other: &Self) -> bool {
        self.m.iter().flatten().zip(other.m.iter().flatten()).all(|(a, b)| a.same(b))
    }
}

impl Same for (u32, Matrix34) {
    fn same(&self, other: &Self) -> bool {
        self.0 == other.0 && self.1.same(&other.1)
    }
}

impl<T: Same> Told<T> {
    /// Calls `tell` with `value` unless it is what was last told successfully; returns whether it called.
    pub(super) fn send<E>(&mut self, value: T, tell: impl FnOnce(T) -> Result<(), E>) -> bool {
        if self.0.is_some_and(|last| last.same(&value)) {
            return false;
        }
        self.0 = tell(value).is_ok().then_some(value);
        true
    }
}

/// What one part's overlay was last told. Shown or hidden is told as the rest is (DOV-27): SteamVR keeps it until this process
/// says otherwise, so it is not asked back each turn (`IsOverlayVisible`, a call into SteamVR's process for each part and each
/// overlay not up, every turn). Nothing else shows or hides these overlays; a show or hide SteamVR refused is told again.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sent1 {
    pub(super) handle: vr::OverlayHandle,
    pub(super) width: Told<f32>,
    pub(super) alpha: Told<f32>,
    /// In the room: what it was told, or (carried, below) what it was meant to be, for the lasers and the parts feed.
    pub(super) transform: Told<Matrix34>,
    pub(super) shown: Told<bool>,
    /// Carried by a controller (batch 1227 B, the held camera's tools), or by the game's frame (`overlay::room`): its device and its pose at the display this turn is for. Its
    /// overlay is then told relative to that controller, so SteamVR keeps it on the hand at every vsync, also while our loop stalls.
    pub(super) carrier: Option<(u32, Matrix34)>,
    /// What it was told relative to its carrier.
    pub(super) relative: Told<(u32, Matrix34)>,
}

/// What each part's overlay was last told, by part. An overlay made anew (a new handle for the part, or one given back and made
/// again, `forget`) starts with nothing told, so everything is told to it. Beside them, what carries each part of this turn ([`Sent::carry`]): a part
/// told for the first time is on its carrier at once, not in the room for a turn while the rest of its menu goes with the hand.
#[derive(Default)]
pub(super) struct Sent(pub(super) HashMap<Zone, Sent1>, HashMap<Zone, (u32, Matrix34)>);

impl Sent {
    /// The page is part of its back's texture, never an overlay of its own.
    pub(super) fn accepts_input(&self, zone: Zone) -> bool {
        let surface = if zone == Zone::Takeover { Zone::SheetBack } else { zone };
        self.0.get(&surface).is_some_and(|s| s.handle != 0 && s.shown.0 == Some(true)
            && s.alpha.0.is_some_and(|a| a > 0.) && s.width.0.is_some_and(|w| w > 0.) && s.transform.0.is_some())
    }

    pub(super) fn to(&mut self, zone: Zone, handle: vr::OverlayHandle) -> &mut Sent1 {
        let told = self.0.entry(zone).or_default();
        if told.handle != handle {
            *told = Sent1 { handle, carrier: self.1.get(&zone).copied(), ..Sent1::default() };
        }
        told
    }

    /// Which parts ride a controller this turn (batch 1227 B): `carrier(zone)` for each part told before, and for each of `up`, some of which may be
    /// told for the first time in it.
    pub(super) fn carry(&mut self, up: &[Zone], carrier: impl Fn(Zone) -> Option<(u32, Matrix34)>) {
        self.1.clear();
        self.1.extend(up.iter().filter_map(|zone| Some((*zone, carrier(*zone)?))));
        for (zone, told) in &mut self.0 {
            told.carrier = carrier(*zone);
        }
    }

    /// `handle` was let go: whatever overlay is made next (whatever handle SteamVR gives it) is told everything.
    pub(super) fn forget(&mut self, handle: vr::OverlayHandle) {
        self.0.retain(|_, told| told.handle != handle);
    }
}

/// Keep the submitted pose and physical width through the down frame. The laser
/// is fresh and may select any chip at this pose. Sampling the next spring step
/// before SteamVR has shown it magnifies a 2 mm depth change at grazing angles.
pub(super) fn submitted_on_edge(quad: &mut Quad, place: &mut Placing, sent: Option<&Sent1>) {
    let shown = presented_camera_quad(*quad, sent, true);
    if shown.width > 0. {
        *quad = shown;
        *place = Placing::At(shown.transform);
    }
}

/// Geometry SteamVR acknowledged for the visible overlay. Both the laser and
/// the parts feed read this, including while the next texture is being painted.
pub(super) fn presented_camera_quad(mut q: Quad, sent: Option<&Sent1>, available: bool) -> Quad {
    if let Some(s) = sent.filter(|s| available && s.shown.0 == Some(true) && s.alpha.0.is_some_and(|a| a > 0.)) {
        if let (Some(at), Some(width)) = (s.transform.0, s.width.0) {
            if q.width > 0. && width > 0. {
                q.height *= width / q.width;
                q.width = width;
                q.transform = at;
                return q;
            }
        }
    }
    q.width = 0.;
    q.height = 0.;
    q
}

// Update the pose of an already-visible control before sampling its hover.
// On a down the caller has retained its submitted pose. Later painting reads
// this same geometry; unchanged width/transform calls are coalesced by Told.
pub(super) fn camera_input_quad(tell: &dyn Tell, q: Quad, place: &Placing, sent: Option<&mut Sent1>, available: bool) -> Quad {
    if let Some(s) = sent {
        if available && s.shown.0 == Some(true) {
            let at = match place { Placing::At(at) => *at, Placing::Room => q.transform };
            s.geometry(tell,q.width,at);
        }
        presented_camera_quad(q,Some(s),available)
    } else {
        presented_camera_quad(q,None,false)
    }
}

impl Sent1 {
    pub(super) fn geometry(&mut self, tell: &dyn Tell, width: f32, at: Matrix34) {
        self.width.send(width, |w| tell.width(self.handle,w));
        if let Some((device, hand)) = self.carrier {
            let relative = (device, space::compose(&space::inverse(&hand), &at));
            if device != DRAWN {
                self.relative.send(relative, |(d, r)| tell.transform_on(self.handle, d, &r));
            } else if !self.relative.0.is_some_and(|(d, was)| d == DRAWN && space::near(&was, &relative.1, 0.0003, 0.00002)) {
                // (It is the same place from frame to frame of the game, but for what rounding makes of it.)
                self.relative.send(relative, |(_, r)| tell.transform(self.handle, &r));
            }
            if self.relative.0.is_some() {
                self.transform.0 = Some(at);
                return;
            }
        } else if self.relative.0.take().is_some() {
            // Back in the room: told there again, even where it was last meant to be.
            self.transform.0 = None;
        }
        self.transform.send(at, |m| tell.transform(self.handle,&m));
    }
}

/// What a part's overlay is to be this turn: hidden, or shown that wide, there, that opaque.
#[derive(Clone, Copy, Debug)]
pub(super) enum Wanted {
    Hidden,
    Shown { width: f32, transform: Matrix34, alpha: f32 },
}

/// What [`tell_part`] says to SteamVR: [`vr::Overlay`], or a recorder in tests.
pub(super) trait Tell {
    fn show(&self, handle: vr::OverlayHandle) -> Result<(), i32>;
    fn hide(&self, handle: vr::OverlayHandle) -> Result<(), i32>;
    fn width(&self, handle: vr::OverlayHandle, width: f32) -> Result<(), i32>;
    fn transform(&self, handle: vr::OverlayHandle, transform: &Matrix34) -> Result<(), i32>;
    fn alpha(&self, handle: vr::OverlayHandle, alpha: f32) -> Result<(), i32>;
    /// Placed relative to tracked device `device`. A recorder that does not know it refuses, and the part is told in the room.
    fn transform_on(&self, handle: vr::OverlayHandle, device: u32, relative: &Matrix34) -> Result<(), i32> {
        let _ = (handle, device, relative);
        Err(-1)
    }
}

impl Tell for vr::Overlay<'_> {
    fn show(&self, handle: vr::OverlayHandle) -> Result<(), i32> {
        vr::Overlay::show(self, handle)
    }
    fn hide(&self, handle: vr::OverlayHandle) -> Result<(), i32> {
        vr::Overlay::hide(self, handle)
    }
    fn width(&self, handle: vr::OverlayHandle, width: f32) -> Result<(), i32> {
        self.set_width_in_meters(handle, width)
    }
    fn transform(&self, handle: vr::OverlayHandle, transform: &Matrix34) -> Result<(), i32> {
        self.set_transform_absolute(handle, transform)
    }
    fn alpha(&self, handle: vr::OverlayHandle, alpha: f32) -> Result<(), i32> {
        self.set_alpha(handle, alpha)
    }
    fn transform_on(&self, handle: vr::OverlayHandle, device: u32, relative: &Matrix34) -> Result<(), i32> {
        self.set_transform_device_relative(handle, device, relative)
    }
}

/// Tells every part's overlay what it is to be this turn: `parts` those up now (the sheet's page, in its back's picture, is not one of
/// its own), every other overlay hidden. Returns the parts shown now that were not up before.
pub(super) fn tell_parts(tell: &dyn Tell, sent: &mut Sent, handles: &HashMap<Zone, vr::OverlayHandle>, parts: impl Iterator<Item = (Zone, Wanted)>) -> Vec<Zone> {
    let mut up = Vec::with_capacity(handles.len());
    let mut shown_now = Vec::new();
    for (zone, wanted) in parts.filter(|(zone, _)| *zone != Zone::Takeover) {
        up.push(zone);
        if let Some(handle) = handles.get(&zone) {
            if tell_part(tell, sent, zone, *handle, wanted) {
                shown_now.push(zone);
            }
        }
    }
    for (zone, handle) in handles {
        if !up.contains(zone) {
            tell_part(tell, sent, *zone, *handle, Wanted::Hidden);
        }
    }
    shown_now
}

/// Tells part `zone`'s overlay `handle` what it is to be, only what differs from what it was last told. Returns whether it was
/// shown now (it was not, or not known to be, up before).
pub(super) fn tell_part(tell: &dyn Tell, sent: &mut Sent, zone: Zone, handle: vr::OverlayHandle, wanted: Wanted) -> bool {
    let told = sent.to(zone, handle);
    match wanted {
        Wanted::Hidden => {
            told.shown.send(false, |_| tell.hide(handle));
            false
        }
        Wanted::Shown { width, transform, alpha } => {
            told.geometry(tell,width,transform);
            told.alpha.send(alpha, |a| tell.alpha(handle, a));
            told.shown.send(true, |_| tell.show(handle))
        }
    }
}

/// A picture of part `zone` was handed to SteamVR this turn, if it took it (`shown`): the usage records count what reached SteamVR, never a hand-over
/// it refused or one with no overlay to take it (review of nightly.64, R7: all four ways counted before they knew, and the records said menus were drawn
/// with no panel of ours to be seen).
pub(super) fn count_handed(handed: &mut HashMap<Zone, u32>, zone: Zone, shown: bool) {
    if shown {
        *handed.entry(zone).or_default() += 1;
    }
}

/// What stands for a whole menu: a page, the tiles around the Quick Menu (their All tools, or their strip), the ring around the wheel.
const WHOLE: [Zone; 4] = [Zone::SheetBack, Zone::WingAll, Zone::QmStrip, Zone::WheelAll];

/// Another whole menu shows from now on, with `up` the parts that do: nothing of one that closed plays over it.
pub(super) fn a_menu_comes(sent: &Sent, up: &[Zone]) -> bool {
    WHOLE.iter().any(|z| up.contains(z) && !sent.0.get(z).is_some_and(|t| t.handle != 0 && t.shown.0 == Some(true)))
}

/// One of VRChat's menus opens, or another in its place: nothing of one that closed plays over it, whether parts of ours show on it or not.
pub(super) fn vrchat_menu_opens(was: super::buttons::Open, now: super::buttons::Open) -> bool {
    now != super::buttons::Open::Closed && now != was
}

/// The parts that go now with the closing effect (`overlay::closing`), of those SteamVR shows, with `up` those that show from now on: a page
/// closed, the menu closed or hidden. None where another menu takes its place, for a part that comes and goes alone (a bloom, a caption), nor
/// for the camera's tools.
pub(super) fn leaving(sent: &Sent, up: &[Zone]) -> Vec<Zone> {
    let shown = |z: Zone| sent.0.get(&z).is_some_and(|t| t.handle != 0 && t.shown.0 == Some(true));
    if a_menu_comes(sent, up) || !WHOLE.iter().any(|z| shown(*z) && !up.contains(z)) {
        return Vec::new();
    }
    let mut gone: Vec<Zone> = sent.0.keys().copied().filter(|z| shown(*z) && !up.contains(z) && !Zone::CAMERA.contains(z)).collect();
    // A page lies under what is on it.
    gone.sort_by_key(|z| *z != Zone::SheetBack);
    gone
}

/// The standalone menu closed by its page's closing: its tiles leave in the turn the page does, as one with it (a turn later, their closing took
/// the place of the page's, which was gone after two pictures). Only the camera's tools stay, and all of it where another menu of ours shows
/// from the next turn on (`after`).
pub(super) fn leaves_with_its_page(panels: &mut Panels, after: Option<Around>, snap: &Snapshot) {
    let tools = panels.all().map(|p| p.placed).filter(|p| Zone::CAMERA.contains(&p.zone)).collect();
    if !matches!(after, Some(Around::QuickMenu | Around::Wheel)) {
        panels.set_open(Some(Around::QuickMenu), tools, snap);
    }
}

/// Whether an overlay of ours is up: one SteamVR took the show of, and was not told to hide since. VRChat's own menu, or a part whose show it
/// refused, is not (R7: what the records called "menu panels up" was the list of what a capture must not cover, VRChat's menu with it).
pub(super) fn ours_up(sent: &Sent) -> bool {
    sent.0.values().any(|told| told.handle != 0 && told.shown.0 == Some(true))
}

/// Whether a part's SteamVR overlay is up: it has a picture and is to be seen. A sheet keeps the page it showed until the next page's first picture comes (I-pageflash).
pub(in crate::overlay::orbit) fn part_shows(panel: &crate::overlay::orbit::Panel) -> bool {
    panel.painted && panel.shown
}

/// Where a sheet's page lies on its back's picture, in rows from its top: one picture only where they are of one width and the page lies whole inside it.
pub fn page_row(back: &crate::overlay::orbit::Panel, page: &crate::overlay::orbit::Panel) -> Option<u32> {
    let rows_a_unit = back.px[1] as f32 / back.placed.rect.height();
    let top = ((page.placed.rect.top() - back.placed.rect.top()) * rows_a_unit).round();
    let fits = back.px[0] == page.px[0] && (page.placed.rect.left() - back.placed.rect.left()).abs() < 0.01 && top >= 0.0 && top as u32 + page.px[1] <= back.px[1];
    fits.then_some(top as u32)
}

/// The sheet as SteamVR is given it: the back's picture (its head, its foot, its hole) with the page's over it in its place, premultiplied. The back is cut where the page
/// is (a capture's hole) and the page to the back's corners ([`crate::overlay::orbit::panels::page_mask`]): one shape.
#[derive(Default)]
pub struct SheetPicture {
    pub pixels: Vec<u8>,
    pub(super) complete_pixels: Option<crate::overlay::orbit::page_painter::Pixels>,
    pub px: [u32; 2],
    /// What each part last gave: the back's whole picture, and the page's with where it lies.
    pub(super) under: Vec<u8>,
    pub(super) over: Vec<u8>,
    pub(super) page_px: [u32; 2],
    pub(super) top: u32,
    /// The page is in it.
    pub(in crate::overlay::orbit) page: bool,
    /// The number of the worker's picture its overlay was last handed, with what `changed` still has to be of it; 0 where it shows something else.
    pub(super) holds: u64,
    /// What changed since it was last shown.
    pub(in crate::overlay::orbit) changed: Option<[u32; 4]>,
}

impl SheetPicture {
    pub fn pixels(&self) -> &[u8] { self.complete_pixels.as_ref().map_or(self.pixels.as_slice(), |p| p.as_slice()) }
    /// Accept the worker's complete picture without compositing or copying pixels on input.
    pub(in crate::overlay::orbit) fn adopt(&mut self, picture: crate::overlay::orbit::page_painter::CompleteSheet) {
        let crate::overlay::orbit::page_painter::CompleteSheet { pixels, px, top, change } = picture;
        // Only what the picture held lacks of it; all of it where that is not the one it was painted from.
        let holds = if self.complete_pixels.is_some() && self.px == px { self.holds } else { 0 };
        let part = change.to_hand_on(holds, px);
        self.complete_pixels = Some(pixels); self.px = px; self.top = top; self.page = true; self.holds = change.number;
        self.changed = crate::overlay::orbit::page_painter::either(self.changed, part);
    }
    /// Its overlay shows something else, or nothing: the next picture is handed on whole.
    pub(in crate::overlay::orbit) fn leave(&mut self) {
        self.page = false;
        self.holds = 0;
    }

    /// Drops CPU pixel staging buffers once menus stay closed so idle RAM stays near zero.
    pub(in crate::overlay::orbit) fn release(&mut self) {
        self.pixels = Vec::new();
        self.complete_pixels = None;
        self.under = Vec::new();
        self.over = Vec::new();
        self.px = [0, 0];
        self.page_px = [0, 0];
        self.page = false;
        self.holds = 0;
        self.changed = None;
    }
    /// The whole again in `rect` (x0, y0, x1, y1 of the back's pixels), and it is to be shown.
    pub(super) fn redo(&mut self, rect: [u32; 4]) {
        let page_px = if self.page { self.page_px } else { [self.px[0], 0] };
        compose_part(&mut self.pixels, &self.under, self.px, &self.over, page_px, self.top, rect);
        self.changed = Some(self.changed.map_or(rect, |c| [c[0].min(rect[0]), c[1].min(rect[1]), c[2].max(rect[2]), c[3].max(rect[3])]));
    }

    /// The back's picture changed in `changed`.
    pub fn back(&mut self, back: &[u8], px: [u32; 2], page_top: u32, changed: [u32; 4]) {
        self.holds = 0;
        if self.complete_pixels.take().is_some() || self.px != px {
            self.px = px;
            self.pixels = vec![0; back.len()];
            self.under = vec![0; back.len()];
            self.page = false;
        }
        self.top = page_top;
        let w = px[0] as usize;
        for y in changed[1]..changed[3].min(px[1]) {
            let (a, b) = ((y as usize * w + changed[0] as usize) * 4, (y as usize * w + changed[2].min(px[0]) as usize) * 4);
            self.under[a..b].copy_from_slice(&back[a..b]);
        }
        self.redo(changed);
    }

    /// The page's picture changed in `changed`; it lies `top` rows down the back's.
    pub fn page(&mut self, page: &[u8], px: [u32; 2], top: u32, changed: [u32; 4]) {
        if self.px[0] != px[0] || top + px[1] > self.px[1] {
            return;
        }
        // The first picture of a page goes in whole.
        let changed = if self.page && self.page_px == px && self.top == top { changed } else { [0, 0, px[0], px[1]] };
        if self.over.len() != page.len() {
            self.over = vec![0; page.len()];
        }
        (self.page, self.page_px, self.top) = (true, px, top);
        let w = px[0] as usize;
        for y in changed[1]..changed[3].min(px[1]) {
            let (a, b) = ((y as usize * w + changed[0] as usize) * 4, (y as usize * w + changed[2].min(px[0]) as usize) * 4);
            self.over[a..b].copy_from_slice(&page[a..b]);
        }
        self.redo([changed[0], changed[1] + top, changed[2], changed[3] + top]);
    }
}

/// `rect` (x0, y0, x1, y1 of the back's pixels) of the sheet's one picture written to `out`: its back with its page over it, `top` rows down, as wide as it.
pub(in crate::overlay::orbit) fn compose_part(out: &mut [u8], back: &[u8], px: [u32; 2], page: &[u8], page_px: [u32; 2], top: u32, rect: [u32; 4]) {
    compose_part_inner(out, back, px, page, page_px, top, rect, false, false);
}

/// Like [`compose_part`], optionally applying the sheet's bottom-corner cut on the fly when `page`
/// is the raw un-cut canvas pixels (avoiding a full-frame intermediate copy in Modern look).
pub(in crate::overlay::orbit) fn compose_part_cut(out: &mut [u8], back: &[u8], px: [u32; 2], page: &[u8], page_px: [u32; 2], top: u32, rect: [u32; 4], cut_corners: bool) {
    compose_part_inner(out, back, px, page, page_px, top, rect, cut_corners, false);
}

/// Like [`compose_part_cut`], fanning rows across the persistent software raster pool when `parallel` is set.
pub(in crate::overlay::orbit) fn compose_part_cut_parallel(out: &mut [u8], back: &[u8], px: [u32; 2], page: &[u8], page_px: [u32; 2], top: u32, rect: [u32; 4], cut_corners: bool, parallel: bool) {
    compose_part_inner(out, back, px, page, page_px, top, rect, cut_corners, parallel);
}

#[inline]
fn compose_span_blend_4(out: &mut [u8], under: &[u8], over: &[u8]) {
    let oa = over[3];
    if oa == 255 {
        out[..4].copy_from_slice(&over[..4]);
    } else {
        let left = 255 - oa as u32;
        for c in 0..4 {
            out[c] = (over[c] as u32 + (under[c] as u32 * left + 127) / 255).min(255) as u8;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn compose_span_fast_avx2(out: &mut [u8], under: &[u8], over: &[u8]) {
    use std::arch::x86_64::*;
    let len = over.len();
    let out_ptr = out.as_mut_ptr();
    let over_ptr = over.as_ptr();
    let alpha_mask = _mm256_set1_epi32(0xFF00_0000u32 as i32);
    let mut i = 0usize;
    // Test 32 pixels (128 bytes) per iteration: opaque sheets copy at full SIMD memory bandwidth.
    while i + 128 <= len {
        let v0 = unsafe { _mm256_loadu_si256(over_ptr.add(i) as *const __m256i) };
        let v1 = unsafe { _mm256_loadu_si256(over_ptr.add(i + 32) as *const __m256i) };
        let v2 = unsafe { _mm256_loadu_si256(over_ptr.add(i + 64) as *const __m256i) };
        let v3 = unsafe { _mm256_loadu_si256(over_ptr.add(i + 96) as *const __m256i) };
        let both = _mm256_and_si256(_mm256_and_si256(v0, v1), _mm256_and_si256(v2, v3));
        if _mm256_testc_si256(both, alpha_mask) != 0 {
            unsafe {
                _mm256_storeu_si256(out_ptr.add(i) as *mut __m256i, v0);
                _mm256_storeu_si256(out_ptr.add(i + 32) as *mut __m256i, v1);
                _mm256_storeu_si256(out_ptr.add(i + 64) as *mut __m256i, v2);
                _mm256_storeu_si256(out_ptr.add(i + 96) as *mut __m256i, v3);
            }
        } else {
            for k in (i..i + 128).step_by(4) {
                compose_span_blend_4(&mut out[k..k + 4], &under[k..k + 4], &over[k..k + 4]);
            }
        }
        i += 128;
    }
    while i + 32 <= len {
        let v0 = unsafe { _mm256_loadu_si256(over_ptr.add(i) as *const __m256i) };
        if _mm256_testc_si256(v0, alpha_mask) != 0 {
            unsafe { _mm256_storeu_si256(out_ptr.add(i) as *mut __m256i, v0) };
        } else {
            for k in (i..i + 32).step_by(4) {
                compose_span_blend_4(&mut out[k..k + 4], &under[k..k + 4], &over[k..k + 4]);
            }
        }
        i += 32;
    }
    while i + 4 <= len {
        compose_span_blend_4(&mut out[i..i + 4], &under[i..i + 4], &over[i..i + 4]);
        i += 4;
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn has_avx2() -> bool {
    static AVX2: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVX2.get_or_init(|| std::arch::is_x86_feature_detected!("avx2"))
}

#[inline]
fn compose_span_fast(out: &mut [u8], under: &[u8], over: &[u8]) {
    debug_assert_eq!(out.len(), over.len());
    debug_assert_eq!(under.len(), over.len());
    #[cfg(target_arch = "x86_64")]
    if over.len() >= 32 && has_avx2() {
        // SAFETY: AVX2 availability verified above; all slices have identical length `over.len()`.
        unsafe { compose_span_fast_avx2(out, under, over) };
        return;
    }
    // Pages are opaque across almost all their area. Test 8 pixels (32 bytes) at once so opaque
    // runs compile to a single bulk copy without per-pixel branching, while preserving the exact
    // premultiplied blend at cut corners and transparent holes.
    const ALPHA_MASK: u64 = 0xFF00_0000_FF00_0000;
    let mut i = 0usize;
    let len = over.len();
    while i + 32 <= len {
        let a0 = u64::from_le_bytes(over[i..i + 8].try_into().unwrap());
        let a1 = u64::from_le_bytes(over[i + 8..i + 16].try_into().unwrap());
        let a2 = u64::from_le_bytes(over[i + 16..i + 24].try_into().unwrap());
        let a3 = u64::from_le_bytes(over[i + 24..i + 32].try_into().unwrap());
        if ((a0 & a1 & a2 & a3) & ALPHA_MASK) == ALPHA_MASK {
            out[i..i + 32].copy_from_slice(&over[i..i + 32]);
        } else {
            for k in (i..i + 32).step_by(4) {
                compose_span_blend_4(&mut out[k..k + 4], &under[k..k + 4], &over[k..k + 4]);
            }
        }
        i += 32;
    }
    while i + 4 <= len {
        compose_span_blend_4(&mut out[i..i + 4], &under[i..i + 4], &over[i..i + 4]);
        i += 4;
    }
}

fn compose_part_inner(out: &mut [u8], back: &[u8], px: [u32; 2], page: &[u8], page_px: [u32; 2], top: u32, rect: [u32; 4], cut_corners: bool, parallel: bool) {
    let w = px[0] as usize;
    let page_rows = top..top + page_px[1];
    let x_start = rect[0];
    let x_end = rect[2].min(px[0]);
    let y_start = rect[1];
    let y_end = rect[3].min(px[1]);
    if x_start >= x_end || y_start >= y_end || w == 0 {
        return;
    }
    let (reach, zoom, corner_row_start) = if cut_corners && page_px[0] > 0 && page_px[1] > 0 {
        let zoom = page_px[0] as f32 / 1024.0;
        let reach = ((super::super::panels::look::sheet_radius().max(super::super::retro::SHEET_CUT) / super::super::panels::PAGE_TO_SHEET) * zoom).ceil() as u32 + 1;
        (reach, zoom, page_px[1].saturating_sub(reach))
    } else {
        (0, 1.0, u32::MAX)
    };
    let right_corner_start = page_px[0].saturating_sub(reach);
    let compose_chunk = |out_chunk: &mut [[u8; 4]], from_row: usize| {
        let rows_in_chunk = out_chunk.len() / w;
        let out_bytes = out_chunk.as_flattened_mut();
        let row_y0 = (from_row as u32).max(y_start);
        let row_y1 = ((from_row + rows_in_chunk) as u32).min(y_end);
        for y in row_y0..row_y1 {
            let local_y = y as usize - from_row;
            let oa = (local_y * w + x_start as usize) * 4;
            let ob = (local_y * w + x_end as usize) * 4;
            let ba = (y as usize * w + x_start as usize) * 4;
            let bb = (y as usize * w + x_end as usize) * 4;
            if !page_rows.contains(&y) {
                out_bytes[oa..ob].copy_from_slice(&back[ba..bb]);
                continue;
            }
            let py = y - top;
            let from = py as usize * w * 4 + x_start as usize * 4;
            if !cut_corners || py < corner_row_start {
                compose_span_fast(&mut out_bytes[oa..ob], &back[ba..bb], &page[from..from + (ob - oa)]);
                continue;
            }
            // Bottom corner rows: cut only left [0..reach) and right [w-reach..w) spans, fast-copy the middle.
            let left_end = x_end.min(reach);
            if x_start < left_end {
                for x in x_start..left_end {
                    let di = (local_y * w + x as usize) * 4;
                    let bi = (y as usize * w + x as usize) * 4;
                    let si = (py as usize * w + x as usize) * 4;
                    let m = super::super::panels::on_the_sheet(x as f32 + 0.5, py as f32 + 0.5, zoom);
                    let ov = if m >= 1.0 {
                        [page[si], page[si + 1], page[si + 2], page[si + 3]]
                    } else {
                        [
                            (page[si] as f32 * m).round() as u8,
                            (page[si + 1] as f32 * m).round() as u8,
                            (page[si + 2] as f32 * m).round() as u8,
                            (page[si + 3] as f32 * m).round() as u8,
                        ]
                    };
                    if ov[3] == 255 {
                        out_bytes[di..di + 4].copy_from_slice(&ov);
                    } else {
                        let left = 255 - ov[3] as u32;
                        for c in 0..4 {
                            out_bytes[di + c] = (ov[c] as u32 + (back[bi + c] as u32 * left + 127) / 255).min(255) as u8;
                        }
                    }
                }
            }
            let mid_start = x_start.max(reach);
            let mid_end = x_end.min(right_corner_start);
            if mid_start < mid_end {
                let moa = (local_y * w + mid_start as usize) * 4;
                let mob = (local_y * w + mid_end as usize) * 4;
                let mba = (y as usize * w + mid_start as usize) * 4;
                let mbb = (y as usize * w + mid_end as usize) * 4;
                let mf = (py as usize * w + mid_start as usize) * 4;
                compose_span_fast(&mut out_bytes[moa..mob], &back[mba..mbb], &page[mf..mf + (mob - moa)]);
            }
            let right_start = x_start.max(right_corner_start).max(left_end);
            if right_start < x_end {
                for x in right_start..x_end {
                    let di = (local_y * w + x as usize) * 4;
                    let bi = (y as usize * w + x as usize) * 4;
                    let si = (py as usize * w + x as usize) * 4;
                    let m = super::super::panels::on_the_sheet(x as f32 + 0.5, py as f32 + 0.5, zoom);
                    let ov = if m >= 1.0 {
                        [page[si], page[si + 1], page[si + 2], page[si + 3]]
                    } else {
                        [
                            (page[si] as f32 * m).round() as u8,
                            (page[si + 1] as f32 * m).round() as u8,
                            (page[si + 2] as f32 * m).round() as u8,
                            (page[si + 3] as f32 * m).round() as u8,
                        ]
                    };
                    if ov[3] == 255 {
                        out_bytes[di..di + 4].copy_from_slice(&ov);
                    } else {
                        let left = 255 - ov[3] as u32;
                        for c in 0..4 {
                            out_bytes[di + c] = (ov[c] as u32 + (back[bi + c] as u32 * left + 127) / 255).min(255) as u8;
                        }
                    }
                }
            }
        }
    };
    let out_px = out.as_chunks_mut::<4>().0;
    if parallel {
        orbiters_ui::software::parallel_rows(out_px, w, y_start as usize, y_end as usize, &compose_chunk);
    } else {
        let start = y_start as usize * w;
        let end = (y_end as usize * w).min(out_px.len());
        compose_chunk(&mut out_px[start..end], y_start as usize);
    }
}

/// The whole sheet as one picture, from its back's and its page's: for the renders and the tests, as [`SheetPicture`] and the worker make it.
pub fn compose_sheet(back: &[u8], back_px: [u32; 2], page: &[u8], page_px: [u32; 2], top: u32) -> Vec<u8> {
    let mut pixels = back.to_vec();
    if back_px[0] != page_px[0] || top + page_px[1] > back_px[1] { return pixels; }
    compose_part(&mut pixels, back, back_px, page, page_px, top, [0, 0, back_px[0], back_px[1]]);
    pixels
}

#[cfg(test)]
mod leaving_tests {
    use super::*;

    /// The standalone menu closed by its page's X, or by Back: page and tiles go together, in one closing, and nothing is left for a second one;
    /// the camera's tools stay. Where VRChat's own Quick Menu is up under it, the tiles stay for that.
    #[test]
    fn a_page_that_closes_its_menu_leaves_with_the_tiles() {
        let _alone = super::super::super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        for (after, stays) in [(None, false), (Some(Around::Camera), false), (Some(Around::QuickMenu), true)] {
            let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, true);
            let page = 1.0;
            panels.takeover_place = Some(sheet_place_at(Zone::Takeover, page));
            panels.back_place = Some(sheet_place_at(Zone::SheetBack, page));
            let turn = |panels: &mut Panels| panels.set_open(Some(Around::QuickMenu), quick_menu_places(1), &snap);
            turn(&mut panels);
            panels.open_all_tools(&snap);
            turn(&mut panels);
            let zones = |panels: &Panels| panels.all().map(|p| p.zone).collect::<Vec<_>>();
            let whole = zones(&panels);
            assert!(whole.contains(&Zone::SheetBack) && whole.contains(&Zone::WingAll), "{whole:?}");
            let sent = up(&whole);
            // As in a turn: the press, this, and then what shows is told.
            panels.close_sheet();
            leaves_with_its_page(&mut panels, after, &snap);
            let left = zones(&panels);
            let gone = leaving(&sent, &left);
            assert!(gone.contains(&Zone::SheetBack), "{after:?}: {gone:?}");
            assert_eq!(!gone.contains(&Zone::WingAll), stays, "{after:?}: {gone:?}, still up {left:?}");
            assert_eq!(!panels.is_empty(), stays, "{after:?}: still up {left:?}");
        }
    }

    fn up(zones: &[Zone]) -> Sent {
        let mut sent = Sent::default();
        for (n, zone) in zones.iter().enumerate() {
            sent.to(*zone, n as vr::OverlayHandle + 1).shown.0 = Some(true);
        }
        sent
    }

    /// A whole menu that goes takes its parts with it, its page first; a page that gives way to another, a part that goes alone and the camera's
    /// tools go without an effect.
    #[test]
    fn a_whole_menu_leaves_and_nothing_less() {
        let around = [Zone::WingAll, Zone::QmQuit, Zone::SheetBack];
        assert_eq!(leaving(&up(&around), &[]).first(), Some(&Zone::SheetBack));
        assert_eq!(leaving(&up(&around), &[]).len(), 3);
        // The page alone closes over the tiles that stay.
        assert_eq!(leaving(&up(&around), &[Zone::WingAll, Zone::QmQuit]), [Zone::SheetBack]);
        // The wheel comes as the tiles go: no effect over it.
        assert_eq!(leaving(&up(&[Zone::WingAll, Zone::QmQuit]), &[Zone::WheelAll]), []);
        // A lone part, and a menu that stays.
        assert_eq!(leaving(&up(&[Zone::WingAll, Zone::QmQuit]), &[Zone::WingAll]), []);
        assert_eq!(leaving(&up(&around), &around), []);
        // Not shown (hidden before): nothing to burn.
        let mut hidden = up(&around);
        hidden.0.values_mut().for_each(|told| told.shown.0 = Some(false));
        assert_eq!(leaving(&hidden, &[]), []);
        // Opened while what closed still plays: any whole menu ends it, a part of its own or the camera's tools do not.
        assert!(a_menu_comes(&up(&[]), &[Zone::WheelAll]) && a_menu_comes(&hidden, &[Zone::SheetBack]));
        assert!(!a_menu_comes(&up(&around), &around) && !a_menu_comes(&up(&[]), &[Zone::QmQuit, Zone::CAMERA[0]]));
        // VRChat's own menu ends it with nothing of ours on it; a menu that closes or stays does not.
        use super::super::buttons::Open;
        assert!(vrchat_menu_opens(Open::Closed, Open::Wheel(0)) && vrchat_menu_opens(Open::QuickMenu(0), Open::Wheel(0)));
        assert!(!vrchat_menu_opens(Open::QuickMenu(0), Open::Closed) && !vrchat_menu_opens(Open::Wheel(1), Open::Wheel(1)));
        let camera = Zone::CAMERA[0];
        assert!(!leaving(&up(&[Zone::WingAll, camera]), &[]).contains(&camera));
        assert_eq!(leaving(&up(&[camera]), &[]), []);
    }
}
