//! Explorer (REQUEST13, `night-1119/explorer-contract.md`), in the tray service: the notice on arriving in a world that has
//! no public 3D picture on Orbiters yet, the two share buttons right after a 3D picture is done ([`Offer`]), and the
//! member's Explorer points. Every surface (the window, the SteamVR overlay's band and camera tools, the desktop's camera
//! tools) draws what [`Status`] says and sends a [`Command`] back; nothing here draws.
//!
//! The notice is welcome, not nagging: at most once per world for this computer's account (remembered on disk), never
//! within [`QUIET`] of the last one, only after the person has been in the world [`SETTLE`], never while a recording, a
//! call, VRChat's camera or N4N0's menu is in the way (the overlay holds it back while its own menus are up,
//! [`Command::NoticeHeld`]), and not at all with Settings' switch off. The world is asked about by its id alone,
//! without signing in.
//!
//! The share buttons belong to one picture, named by [`Offer::id`]: a press says which picture it was for, and a press
//! for another picture than the one offered now does nothing. A share is a Photos & captures job (the same upload
//! records, preparation and server calls, through N4N0's menu's [`super::menu_shares`], which waits for the 3D view);
//! it is said done only when Orbiters' answer shows it (`item.public`, the grants asked for), and what it earned is what
//! THAT answer says (its `explorer`, with the upload's for a picture uploaded by this share): reading the points before
//! and after would count another share or a removal in between.

use orbiters_core::locks::*;
use orbiters_core::app_log::OrLog as _;
use super::rest::Part;
use super::Shared;
use crate::controller::shares::{Outcome, ShareJob};
use orbiters_core::account::Server;
use orbiters_core::explorer::{self as ex, Explorer, PublicCaptures, Title, WorldLookup};
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long after the person ARRIVED in a world (VRChat's loading screen gone, its log says the local player is in the room) it may
/// be said that it has no 3D picture yet: so that it does not land on the first frame (batch 1201 B round 3, Enzo: "I got a 'No 3D
/// picture yet' popup before the world even finished to load. Wait for the user to arrive in the world to show that."). Until then
/// it counted 25 s from VRChat's "Joining" line, which a long load outlasts.
pub const SETTLE: Duration = Duration::from_secs(2);
/// Where that VRChat's own log is not read (the launcher's reader says so, `Travels::read`): its arrival is taken as done this long
/// after the join, unless VRChat's main log said the local player arrived before.
pub const UNREAD_ARRIVAL: Duration = Duration::from_secs(45);

/// The join followed, as VRChat's log tells it: the world, the place (world and instance) and how many joins its log named so far
/// (a second join to the same place is another), and whether the local player is in it (`None`: that VRChat's log is not read).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Join {
    pub world: String,
    pub place: String,
    pub joins: u32,
    pub entered: Option<bool>,
    /// VRChat's main log (the watcher of [`crate::state::VrchatStatus::world`]) says the local player arrived.
    pub main_log_arrived: bool,
}

/// The join of the VRChat followed now (the one pictures are taken in), from the launcher's reader of its own log (`Travels`, batch
/// 1202): its last join and whether the player entered it; where that reader has read nothing, from VRChat's main log alone.
pub fn join_now(snap: &crate::state::Snapshot) -> Option<Join> {
    if !snap.vrchat.running {
        return None;
    }
    let world = &snap.vrchat.world;
    let run = snap.vrchat.runs.iter().find(|r| r.target).or(snap.vrchat.runs.first());
    if let Some(t) = run.map(|r| &r.travels).filter(|t| t.read) {
        let place = t.at.clone()?;
        let id = place.split(':').next().unwrap_or_default().to_string();
        return ex::is_world_id(&id).then(|| Join { world: id, place, joins: t.joins, entered: Some(t.entered), main_log_arrived: world.arrived });
    }
    let id = world.world_id.clone().filter(|w| world.in_world && ex::is_world_id(w))?;
    let place = format!("{id}:{}", world.instance.clone().unwrap_or_default());
    Some(Join { world: id, place, joins: 0, entered: None, main_log_arrived: world.arrived })
}

/// When the player arrived in the place joined at `since`, given what the log says now (`join`) and what was known (`was`): at once when
/// the log says they entered (kept until a new join); never while it says they have not (loading, or left the room); where the log
/// is not read, when VRChat's main log says so, or [`UNREAD_ARRIVAL`] after the join.
pub fn arrival(join: &Join, since: Instant, now: Instant, was: Option<Instant>) -> Option<Instant> {
    match join.entered {
        Some(true) => was.or(Some(now)),
        Some(false) => None,
        None => was.or((join.main_log_arrived || now.duration_since(since) >= UNREAD_ARRIVAL).then_some(now)),
    }
}

/// VRChat is loading a world now (its log says the player has not entered the place joined): nothing world-triggered shows then.
pub fn loading(snap: &crate::state::Snapshot) -> bool {
    join_now(snap).is_some_and(|j| j.entered == Some(false))
}

/// The join the explorer follows: its world and place, since when, when the player arrived (none: not yet), whether its world was
/// asked about.
#[derive(Clone, Debug)]
struct Here {
    world: String,
    key: (String, u32),
    since: Instant,
    arrived: Option<Instant>,
    asked: bool,
}
/// The least time between two notices, whatever the worlds.
pub const QUIET: Duration = Duration::from_secs(10 * 60);
/// How long a notice waits behind what is in the way before it is let go for this visit.
pub const HOLD_MAX: Duration = Duration::from_secs(3 * 60);
/// How long a notice shows.
pub const NOTICE_MS: u64 = 12_000;
/// How long the share buttons stay after a picture with nothing pressed, and after a share ended.
pub const OFFER_MS: u64 = 3 * 60_000;
pub const RESULT_MS: u64 = 30_000;
/// How long the list of the worlds with a public 3D picture is good for.
const LISTED_FOR: Duration = Duration::from_secs(5 * 60);
/// Worlds remembered as told, per account (the oldest go first).
const REMEMBERED: usize = 4000;
/// How often the member's points are read again while signed in.
const POINTS_EVERY: Duration = Duration::from_secs(10 * 60);

pub const NOTICE_TITLE: &str = mark("No 3D picture of this world yet");
pub const NOTICE_WHY: &str = mark("Be the first to share one publicly");
pub const NOTICE_EARNS: &str = mark("Be the first to share one publicly: +1 Explorer point");
pub const TAKE: &str = mark("Take a 3D picture");
pub const EXPLORER_POINTS: &str = mark("Explorer points");
pub const NOTICES_SWITCH: &str = mark("Worlds without a 3D picture");
pub const NOTICES_SWITCH_WHY: &str = mark("When you arrive in a world that has no public 3D picture yet, N4N0 says so once, so you can take the first one.");
pub const NOT_NOW: &str = mark("Not now");
/// Batch 1215 (Enzo, 2026-12-14: 'add a button "don't show again"'): the card's own row, apart from its cross (which closes this
/// one card only). It turns [`NOTICES_SWITCH`] off: no more of these cards, in any world, from that moment.
pub const DONT_SHOW: &str = mark("Don't show again");
pub const DONT_SHOW_WHY: &str = mark("No more of these cards, in any world. Settings › Orbiters account turns them back on.");
/// What the card says, for a moment, once "Don't show again" was pressed.
pub const OFF_DONE: &str = mark("You won't see these cards again");
pub const OFF_WHERE: &str = mark("Turn them back on in Settings › Orbiters account › Worlds without a 3D picture.");
/// Batch 1235 (Enzo: 'make this popup appear lower on the view so it's less annoying and add a "don't ask again" button'): the row of
/// the card of a 3D picture just taken that turns those cards off, the settings' switch that is the way back, and what the card says once
/// pressed.
pub const DONT_ASK: &str = mark("Don't ask again");
pub const OFFER_OFF_DONE: &str = mark("You won't be asked again");
pub const OFFER_OFF_WHERE: &str = mark("Beside VRChat's camera the same buttons stay. Settings › Orbiters account › Share a 3D picture just taken turns this back on.");
pub const OFFERS_SWITCH: &str = mark("Share a 3D picture just taken");
pub const OFFERS_SWITCH_WHY: &str = mark("After a 3D picture, a small card low in the view offers to share it. Beside VRChat's camera the same buttons always show.");
/// How long the card says so before it goes.
pub const OFF_SAID_MS: u64 = 5_000;

/// The time now, Unix ms.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub notice: Option<WorldNotice>,
    pub offer: Option<Offer>,
    /// The signed-in member's points and title, once read.
    pub points: Option<Explorer>,
    /// "Share 3D capture" on the Quick Menu's side tiles (REQUEST18 3), while it is offered ([`share_here`]).
    #[serde(default)]
    pub share_here: Option<ShareHere>,
}

/// The capture "Share 3D capture" offers (REQUEST18 3: "when a 3D capture have been done but none uploaded publicly, a
/// button Share 3D capture on the side panel with a small thumbnail of the capture"): the world the person is in has a
/// capture on this computer that can be shared, and none of this world's captures here was shared publicly by this account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShareHere {
    /// The capture: its folder (its thumbnail is there), as History names it.
    pub key: String,
    pub world_id: String,
    pub world_name: String,
    /// How its last share from the tile ended when it did not go (a failure, the daily limit, explicit content): said on
    /// the tile until it is pressed again.
    #[serde(default)]
    pub last: Option<Step>,
}

/// One of this computer's captures of the world the person is in, as [`share_here`] weighs it.
#[derive(Clone, Debug, PartialEq)]
pub struct HereCapture {
    pub key: String,
    pub world_name: String,
    /// When it was taken, Unix seconds.
    pub taken: u64,
    /// It has its 3D view, or what makes one (its frames, depth and keyframes are all still there).
    pub shareable: bool,
    /// This account's upload records say it is public on Orbiters.
    pub public: bool,
}

/// What "Share 3D capture" offers in world `world_id`, from this computer's captures of it (REQUEST18 3). Nothing when no
/// capture of it is here, nor when one of them is shared publicly already (by this account, as its upload records say,
/// or by a share confirmed in this run); else the newest that can be shared.
pub fn share_here(world_id: &str, captures: &[HereCapture], public_now: bool) -> Option<ShareHere> {
    if public_now || captures.iter().any(|c| c.public) {
        return None;
    }
    let newest = captures.iter().filter(|c| c.shareable).max_by_key(|c| c.taken)?;
    Some(ShareHere { key: newest.key.clone(), world_id: world_id.to_string(), world_name: newest.world_name.clone(), last: None })
}

/// This computer's captures of world `world_id` in `sessions_dir`, and whether this account shared each publicly (`uploads`:
/// its upload records). Only their manifests are read, not their files' sizes: it runs when the world changes, a capture is
/// saved or a share ends.
pub fn captures_of(sessions_dir: &Path, world_id: &str, uploads: &[(PathBuf, orbiters_core::shares::Item)]) -> Vec<HereCapture> {
    let Ok(entries) = std::fs::read_dir(sessions_dir) else { return Vec::new() };
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = Vec::new();
    for dir in entries.flatten().map(|e| e.path()).filter(|d| d.is_dir()) {
        let Ok(manifest) = orbiters_core::bundle::read_manifest(&dir) else { continue };
        let Some(world) = manifest.world.as_ref().filter(|w| w.id.as_deref() == Some(world_id)) else { continue };
        let ready = orbiters_core::reconstruction::read_report(&dir).is_some();
        let stats = &manifest.stats;
        let makes_one = !orbiters_core::cleanup::trimmed(&dir) && stats.depth_frames > 0 && !(stats.frames > 0 && stats.keyframes == 0);
        let folder = name(&dir);
        let public = uploads.iter().any(|(path, item)| item.public && (*path == dir || name(path) == folder));
        out.push(HereCapture {
            key: dir.to_string_lossy().into_owned(),
            world_name: world.name.clone().unwrap_or_default(),
            taken: crate::controller::shares::unix(&manifest.created_utc),
            shareable: ready || makes_one,
            public,
        });
    }
    out
}

/// "No 3D picture of this world yet", while it is up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldNotice {
    pub id: u64,
    pub world_id: String,
    pub world_name: String,
    /// What a picture here would earn, when the server said.
    pub earns: Option<f64>,
    pub until_ms: u64,
    pub for_ms: u64,
    /// The avatar worn cannot take a 3D picture (no capture kit): one to switch to (batch 1129 D, [`super::notice_switch`]).
    #[serde(default)]
    pub switch: Option<super::notice_switch::Switch>,
    /// "Don't show again" was pressed on it (batch 1215): these cards are off, and for [`OFF_SAID_MS`] it only says where to turn
    /// them back on; any press on it then closes it.
    #[serde(default)]
    pub off: bool,
}

impl WorldNotice {
    pub fn up(&self, now_ms: u64) -> bool {
        now_ms < self.until_ms
    }

    /// "Don't show again" pressed at `now_ms`: it says so for [`OFF_SAID_MS`] from now, whole at once (its fade in where it was).
    pub fn turned_off(&mut self, now_ms: u64) {
        let came = self.until_ms.saturating_sub(self.for_ms).min(now_ms);
        self.off = true;
        self.until_ms = now_ms + OFF_SAID_MS;
        self.for_ms = self.until_ms - came;
    }

    /// Pointed at, at `now_ms` (batch 1201 B): it stays its whole time from now, its fade in where it was (it shows whole at
    /// once, even half way through its fade out), never less than it had. Says whether that changed anything.
    pub fn pointed(&mut self, now_ms: u64) -> bool {
        if !self.up(now_ms) || self.off {
            return false;
        }
        let until = now_ms + NOTICE_MS;
        if until <= self.until_ms {
            return false;
        }
        self.for_ms += until - self.until_ms;
        self.until_ms = until;
        true
    }
}

/// The two buttons after a 3D picture, and how its shares went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    /// The picture's identity: what every press names ([`offer_id`]).
    pub id: u64,
    /// Its folder, as History names it.
    pub key: String,
    pub world_id: String,
    /// What sharing it publicly would earn, when the world's lookup said ([`ex::WorldLookup::next_earns`]).
    pub would_earn: Option<f64>,
    pub until_ms: u64,
    pub public: Step,
    pub people: Step,
    /// Where the picture itself stands (batch 1201 B round 2): saved, its 3D view being made, ready.
    #[serde(default)]
    pub stage: OfferStage,
    /// Offered because the picture was just taken (not by "Share 3D capture" later): the band before the eyes, or the corner of
    /// VRChat's window, says it when VRChat's camera and its buttons are not there to.
    #[serde(default)]
    pub fresh: bool,
    /// "Don't ask again" was pressed on its card (batch 1235): until then the card says where to turn it back on; 0: it was not. The
    /// picture itself stays offered beside VRChat's camera.
    #[serde(default)]
    pub off_until_ms: u64,
}

/// Where a picture offered for sharing stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum OfferStage {
    /// Saved; its 3D view not begun yet.
    #[default]
    Saved,
    /// Its 3D view being made (how far, when it is the one being made).
    Reconstructing(Option<f32>),
    /// Its 3D view is made: it shows in 3D, and a share goes at once.
    Ready,
}

/// Where the picture in folder `key` stands now: made (its report is there), being made (how far), waiting to be, or saved.
pub fn offer_stage(key: &str, snap: &crate::state::Snapshot) -> OfferStage {
    let name = Path::new(key).file_name().map(|n| n.to_os_string());
    let is = |p: &Path| name.is_some() && p.file_name().map(|n| n.to_os_string()) == name;
    if let Some(job) = snap.reconstruction.as_ref().filter(|j| is(&j.session_dir)) {
        return OfferStage::Reconstructing(Some(job.progress.clamp(0.0, 1.0)));
    }
    if snap.reconstruct_queue.iter().any(|d| is(d)) {
        return OfferStage::Reconstructing(None);
    }
    if let Some(away) = snap.away(Path::new(key)) {
        return OfferStage::Reconstructing(Some(away.fraction));
    }
    if orbiters_core::reconstruction::read_report(Path::new(key)).is_some() {
        return OfferStage::Ready;
    }
    OfferStage::Saved
}

/// Its stage in a few words: "Saved", "Making its 3D view 42%", "Ready in 3D".
pub fn stage_words(stage: OfferStage) -> String {
    match stage {
        OfferStage::Saved => tr("3D picture saved").into(),
        OfferStage::Reconstructing(Some(k)) => orbiters_i18n::tr!("Making its 3D view {percent}", percent = orbiters_ui::format::percent(k as f64, 1.0)),
        OfferStage::Reconstructing(None) => tr("Its 3D view is next in line").into(),
        OfferStage::Ready => tr("3D picture ready").into(),
    }
}

impl Offer {
    /// Something runs: its buttons wait.
    pub fn busy(&self) -> bool {
        matches!(self.public, Step::Busy { .. }) || matches!(self.people, Step::Busy { .. })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Step {
    #[default]
    Idle,
    /// On its way: its 3D view still being made, or how far its files went (0 to 1, none before they go).
    Busy { making: bool, sent: Option<f32> },
    Done(Done),
    /// It is explicit: confirming that is done in Photos & captures.
    Explicit,
    /// Refused: 30 first public shares in 24 hours. Nothing changed; tomorrow, or to friends now.
    Limited,
    Failed(String),
}

/// A share Orbiters confirmed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// Friends it was shared with (a "Share to …").
    pub people: u32,
    /// What it earned (a public share): none when the points could not be read before or after.
    pub earned: Option<f64>,
    /// Why it earned nothing, when it did not.
    pub nothing: Option<Nothing>,
    /// The member's points after it.
    pub after: Option<Explorer>,
    /// A title reached by it.
    pub reached: Option<Title>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Nothing {
    /// The world already has its three ranked pictures.
    WorldHasThree,
    /// This picture was shared publicly before: it earned then.
    SharedBefore,
    /// Orbiters did not say why.
    Unknown,
}

/// Why nothing was earned, from what the world's lookup said before the share and whether the picture was public before.
pub fn why_nothing(would_earn: Option<f64>, public_before: bool) -> Nothing {
    if public_before {
        Nothing::SharedBefore
    } else if would_earn == Some(0.0) {
        Nothing::WorldHasThree
    } else {
        Nothing::Unknown
    }
}

/// What a surface asks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// "Take a 3D picture" on notice `id`.
    NoticeTake { id: u64 },
    /// Its close.
    NoticeDismiss { id: u64 },
    /// Its "Don't show again" (batch 1215): these cards off for every world, at once (the settings' switch turned off).
    NoticeOff { id: u64 },
    /// Its avatar switch (batch 1129 D): the avatar it names put on.
    NoticeSwitch { id: u64 },
    /// It could not show: a menu is up. It waits (a little).
    NoticeHeld { id: u64 },
    /// A laser or the pointer is on it (batch 1201 B, Enzo: "if the user is pointing at it, it resets the countdown"): its
    /// time starts again, so that it does not go while a press is coming. Said again while it stays pointed at.
    NoticePointed { id: u64 },
    /// "Share publicly" on the picture `offer`; `confirmed` the first time's question was answered yes (the settings
    /// remember it).
    SharePublic { offer: u64, confirmed: bool },
    /// "Share to …" sent: the friends chosen (VRChat user id, name).
    ShareTo { offer: u64, recipients: Vec<(String, String)> },
    /// The buttons put away.
    OfferDismiss { offer: u64 },
    /// "Don't ask again" on its card (batch 1235): no more of these cards, for any picture (the settings' switch turned off).
    OfferOff { offer: u64 },
    /// "Share 3D capture" under the Quick Menu put away by its cross, for the capture `key` (batch 1201 B round 2): not offered again
    /// in this run (another capture may be).
    ShareHereDismiss { key: String },
    /// A laser or the pointer is on its card (batch 1201 B round 2): it stays at least [`OFFER_MS`] from now.
    OfferPointed { offer: u64 },
    /// A share asked before its 3D view was made, still waiting for it, called off (`public`: the public one, else the friends'):
    /// nothing is sent. Once its upload began it goes on (Photos & captures can stop it).
    ShareCancel { offer: u64, public: bool },
    /// "Share 3D capture" on the Quick Menu's side tiles (REQUEST18 3) for the capture `key` it offers: shared publicly
    /// as "Share publicly" shares a picture, its question answered when `confirmed`.
    ShareCapture { key: String, confirmed: bool },
}

/// A picture's identity from its folder's name (whichever way its path is written).
pub fn offer_id(key: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let name = Path::new(key).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    h.finish() | 1
}

/// What stands in the notice's way now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InTheWay {
    pub recording: bool,
    pub call: bool,
    pub camera_open: bool,
    pub menu_open: bool,
}
impl InTheWay {
    pub fn any(self) -> bool {
        self.recording || self.call || self.camera_open || self.menu_open
    }
}

/// What to do with a world that has no public 3D picture, now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Show,
    /// Not yet: in the world too short a time, something in the way, too soon after the last.
    Wait,
    /// Not on this visit.
    Drop,
}

/// The notice's rules (tested alone): `since` in the world this long, `told` already about this world, the last notice
/// `last` ago, `held` the notice waited this long behind something.
pub fn decide(on: bool, told: bool, since: Duration, last: Option<Duration>, way: InTheWay, waited: Duration) -> Decision {
    if !on || told {
        return Decision::Drop;
    }
    if since < SETTLE {
        return Decision::Wait;
    }
    if waited > HOLD_MAX {
        return Decision::Drop;
    }
    if way.any() || last.is_some_and(|l| l < QUIET) {
        return Decision::Wait;
    }
    Decision::Show
}

/// What a press on the notice did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// For no notice up now (another one, or it went): nothing.
    Nothing,
    /// "Take a 3D picture" (the card): one is taken.
    Take,
    /// Its cross: it goes, and that world is not told again.
    Closed,
}

/// The press `command` on the notice `up` (Request20, tested alone): the card takes a 3D picture; the cross closes it,
/// and its world is put with this account's worlds told (it was when the notice came: again here, so that a write that
/// failed then cannot bring it back on the next visit), never another world. A press for a notice no longer up does
/// nothing.
fn notice_pressed(command: &Command, up: Option<&WorldNotice>, told: &mut Told, account: &str) -> Pressed {
    let (id, take) = match *command {
        Command::NoticeTake { id } => (id, true),
        Command::NoticeDismiss { id } => (id, false),
        _ => return Pressed::Nothing,
    };
    let Some(notice) = up.filter(|n| n.id == id) else { return Pressed::Nothing };
    if take {
        return Pressed::Take;
    }
    told.add(account, &notice.world_id);
    Pressed::Closed
}

/// Worlds told about, per account, on disk.
#[derive(Default, Serialize, Deserialize)]
struct Told {
    accounts: BTreeMap<String, Vec<String>>,
}

fn told_path() -> PathBuf {
    orbiters_core::paths::local_data_root().join("explorer-worlds.json")
}

impl Told {
    fn read(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn has(&self, account: &str, world: &str) -> bool {
        self.accounts.get(account).is_some_and(|w| w.iter().any(|x| x == world))
    }
    fn add(&mut self, account: &str, world: &str) {
        let worlds = self.accounts.entry(account.to_string()).or_default();
        if !worlds.iter().any(|x| x == world) {
            worlds.push(world.to_string());
        }
        let over = worlds.len().saturating_sub(REMEMBERED);
        worlds.drain(..over);
    }
    fn write(&self, path: &Path) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).or_log("a folder could not be made");
            }
            orbiters_core::write_atomic(path, &bytes).or_log("a file could not be written");
        }
    }
}

/// A share asked from the buttons.
struct Asked {
    public: bool,
    people: Vec<String>,
    since: Instant,
    /// What was asked, to ask it again once after a "not ready" ([`after_refusal`]).
    ask: orbiters_n4n0_core::captures::ShareAsk,
    /// Whose it is.
    epoch: u64,
    retried: bool,
    retry_at: Option<Instant>,
    /// The refused job, while its retry is not listed yet.
    skip_job: Option<String>,
}

/// How long a share refused because Orbiters is not ready waits before it is asked again, once.
pub const RETRY_AFTER: Duration = Duration::from_secs(15);
pub const LIMIT_TITLE: &str = mark("Daily limit reached");
pub const LIMIT_WHY: &str = mark("Share it publicly tomorrow, or to friends now.");
pub const NOT_READY: &str = mark("Orbiters is getting ready: try again in a moment");

/// What follows a share refused as `refused`, `retried` already or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterRefusal {
    /// Not a refusal said in its own way: as the answer says.
    AsAnswered,
    /// Orbiters not ready: asked again once, by itself, in a moment.
    RetryOnce,
    /// Still not ready after that: said, and pressing tries again.
    NotReady,
    /// The daily limit: said plainly.
    Limited,
}

pub fn after_refusal(refused: Option<crate::controller::shares::Refusal>, retried: bool) -> AfterRefusal {
    use crate::controller::shares::Refusal;
    match refused {
        Some(Refusal::DailyLimit) => AfterRefusal::Limited,
        Some(Refusal::NotReady) if !retried => AfterRefusal::RetryOnce,
        Some(Refusal::NotReady) => AfterRefusal::NotReady,
        None => AfterRefusal::AsAnswered,
    }
}

/// What the explorer keeps between ticks.
#[derive(Default)]
pub(super) struct ExplorerState {
    /// The join followed (batch 1201 B round 3: arrival, not the join line, starts the notice's settle).
    here: Option<Here>,
    /// The worlds with a public 3D picture, as the server last listed them.
    listed: Option<(Server, PublicCaptures, Instant)>,
    /// A world answered as having none, waiting to be told (since when it waits).
    candidate: Option<(String, Instant)>,
    last_notice: Option<Instant>,
    next_id: u64,
    told: Option<Told>,
    /// The share asked per offer side.
    public: Option<Asked>,
    people: Option<Asked>,
    points_at: Option<(Instant, String)>,
    /// The overlay held the notice back at this time last.
    held: Option<Instant>,
    /// What "Share 3D capture" was last looked for with (the world, the account, the captures and shares then), and when.
    share_scan: Option<(String, Instant)>,
    /// Worlds a public share was confirmed for in this run: the tile is not offered there again, whatever the records
    /// say yet.
    shared_worlds: std::collections::HashSet<String>,
    /// Captures whose "Share 3D capture" was put away by its cross in this run (batch 1201 B round 2): not offered again.
    share_put_away: std::collections::HashSet<u64>,
}

impl ExplorerState {
    /// What `server`'s list says of `world`, while it is good.
    fn listed(&self, server: Server, world: &str) -> Option<WorldLookup> {
        self.listed.as_ref().filter(|(from, _, at)| *from == server && at.elapsed() < LISTED_FOR).map(|(_, l, _)| l.of(world))
    }
}

/// The explorer's own thread: a look once a second while there is something to follow (a world, a notice, an offer), else when
/// there comes to be.
pub(super) fn spawn(ctl: Shared) {
    ctl.schedule(
        super::scheduler::Lane::Local,
        "explorer",
        |s| {
            let e = &s.explorer;
            (s.vrchat.running, Part::of(&s.vrchat.world), Part::of(&s.account), s.settings.development, e.notice.is_some(), e.offer.is_some(), e.share_here.is_some(), s.worn_kit)
        },
        |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return super::scheduler::Step::Done;
            }
            super::scheduler::Step::Wait(ctl.explorer_tick())
        },
    );
}

impl super::Controller {
    /// On its own thread: arrival in a world, the offer's shares and timeouts, the points. How long until the next look
    /// (never, but for what it watches, with nothing to follow).
    pub(super) fn explorer_tick(self: &Shared) -> Option<Duration> {
        let snap = self.view();
        let server = if snap.settings.development { Server::Development } else { Server::Production };
        let now = Instant::now();
        let mut s = self.explorer.locked();
        // The join, then the arrival (batch 1201 B round 3): a new join (another world, another instance, the same one again) starts
        // over, and takes away what was pending or shown for the last.
        let world = &snap.vrchat.world;
        let join = join_now(&snap);
        let key = join.as_ref().map(|j| (j.place.clone(), j.joins));
        if key != s.here.as_ref().map(|h| h.key.clone()) {
            s.here = join.as_ref().map(|j| Here { world: j.world.clone(), key: (j.place.clone(), j.joins), since: now, arrived: None, asked: false });
            s.candidate = None;
            if self.explorer_status().notice.is_some() {
                self.update(|st| st.explorer.notice = None);
            }
        }
        if let (Some(h), Some(j)) = (s.here.as_mut(), join.as_ref()) {
            h.arrived = arrival(j, h.since, now, h.arrived);
        }
        let account = account_key(&snap);
        let on = snap.settings.explorer.world_notices;
        if let Some(Here { world: world_id, arrived, asked, .. }) = s.here.clone() {
            let told = s.told.get_or_insert_with(|| Told::read(&told_path())).has(&account, &world_id);
            // Asked about at the join (the whole list, no world named; nothing shown): the answer is there by the arrival.
            if on && !told && !asked {
                s.here.as_mut().unwrap().asked = true;
                match s.listed(server, &world_id) {
                    Some(lookup) => {
                        if !lookup.has_public {
                            s.candidate = Some((world_id.clone(), now));
                        }
                    }
                    None => self.explorer_look_up(server, world_id.clone(), true),
                }
            }
            if let Some((cand, waiting)) = s.candidate.clone().filter(|(c, _)| *c == world_id) {
                let way = InTheWay {
                    recording: snap.is_capturing() || snap.capture.state == crate::state::CaptureState::Stopping,
                    call: snap.n4n0.calls.call.is_some(),
                    camera_open: snap.camera_open_said == Some(true),
                    menu_open: snap.n4n0.screen_open || snap.n4n0.calls.menu_open,
                };
                // Counted from the arrival only: a long load neither lets it come early nor uses up its patience.
                let in_world = arrived.map_or(Duration::ZERO, |a| now.duration_since(a));
                let waited = arrived.map_or(Duration::ZERO, |a| now.duration_since(waiting.max(a)));
                match decide(on, told, in_world, s.last_notice.map(|l| now.duration_since(l)), way, waited) {
                    Decision::Show if self.explorer_status().notice.is_none() => {
                        s.next_id += 1;
                        let earns = s.listed.as_ref().map(|(_, l, _)| l.of(&cand).next_earns);
                        let notice = WorldNotice {
                            id: s.next_id,
                            world_id: cand.clone(),
                            world_name: world.world_name.clone().unwrap_or_default(),
                            earns,
                            until_ms: now_ms() + NOTICE_MS,
                            for_ms: NOTICE_MS,
                            switch: None,
                            off: false,
                        };
                        s.candidate = None;
                        s.held = None;
                        s.last_notice = Some(now);
                        let told = s.told.get_or_insert_with(Told::default);
                        told.add(&account, &cand);
                        told.write(&told_path());
                        self.update(|st| st.explorer.notice = Some(notice.clone()));
                    }
                    Decision::Drop => s.candidate = None,
                    _ => {}
                }
            }
        }
        // A notice whose time is over goes; one for another world than this one too.
        let status = self.explorer_status();
        if let Some(n) = status.notice.as_ref() {
            // Turned off in Settings while it is up (not by its own "Don't show again", which says so for a moment): it goes at once.
            if !n.up(now_ms()) || (!on && !n.off) || s.here.as_ref().is_none_or(|h| h.world != n.world_id || h.arrived.is_none()) {
                self.update(|st| st.explorer.notice = None);
            } else {
                // Its avatar switch, as VRChat says the avatar worn is (batch 1129 D).
                let (kit, wearing) = (snap.worn_kit, snap.n4n0.avatar_id.clone());
                let avatars = orbiters_core::paths::avatars_dir();
                self.update_if(|st| st.explorer.notice.as_mut().is_some_and(|n| super::notice_switch::follow(n, kit, wearing.as_deref(), &avatars)));
            }
        }
        // The offer: its shares, then its time.
        self.explorer_follow_shares(&mut s, &snap);
        let status = self.explorer_status();
        if let Some(offer) = status.offer.as_ref() {
            let recording = snap.is_capturing();
            // Its time over (and nothing of it running), or the next picture begun. VRChat's camera closing no longer takes the buttons
            // away (batch 1201 B round 2, Enzo: a button "right after the picture is taken"): the band before the eyes, or the corner of
            // VRChat's window, has them then.
            if (now_ms() >= offer.until_ms && !offer.busy()) || recording {
                self.update(|st| st.explorer.offer = None);
                s.public = None;
                s.people = None;
            } else {
                // Saved, its 3D view being made, ready: what its card says under its buttons.
                let stage = offer_stage(&offer.key, &snap);
                let id = offer.id;
                self.update_if(|st| match st.explorer.offer.as_mut().filter(|o| o.id == id && o.stage != stage) {
                    Some(o) => {
                        o.stage = stage;
                        true
                    }
                    None => false,
                });
            }
        }
        // "Share 3D capture": looked for again when what it depends on changed.
        self.explorer_share_here(&mut s, &snap, &account);
        // The points: while signed in, now and then; gone at sign-out.
        if account.is_empty() {
            if status.points.is_some() {
                self.update(|st| st.explorer.points = None);
            }
            s.points_at = None;
        } else if s.points_at.as_ref().is_none_or(|(at, who)| *who != account || at.elapsed() > POINTS_EVERY) {
            s.points_at = Some((now, account.clone()));
            self.explorer_read_points();
        }
        let status = self.explorer_status();
        if s.here.is_some() || status.notice.is_some() || status.offer.is_some() || s.public.is_some() || s.people.is_some() {
            return Some(Duration::from_secs(1));
        }
        s.points_at.as_ref().map(|(at, _)| super::rest::until(Some(*at), POINTS_EVERY) + Duration::from_secs(1))
    }

    fn explorer_status(&self) -> Status {
        self.view().explorer.clone()
    }

    /// Reads the worlds with a public 3D picture, on a thread, and finds `world_id` among them here; `notice`: for the arrival.
    fn explorer_look_up(self: &Shared, server: Server, world_id: String, notice: bool) {
        let ctl = self.clone();
        orbiters_core::threads::start("explorer-look-up", move || {
            let Some(captures) = orbiters_core::account::Api::new(server).public_captures().ok().flatten() else { return };
            let lookup = captures.of(&world_id);
            let mut s = ctl.explorer.locked();
            s.listed = Some((server, captures, Instant::now()));
            if notice && !lookup.has_public && s.here.as_ref().is_some_and(|h| h.world == world_id) {
                s.candidate = Some((world_id.clone(), Instant::now()));
            }
            drop(s);
            // The offer of a picture of this world says what it would earn.
            let earns = lookup.next_earns;
            ctl.update_if(|st| match st.explorer.offer.as_mut().filter(|o| o.world_id == world_id && o.would_earn != Some(earns)) {
                Some(o) => {
                    o.would_earn = Some(earns);
                    true
                }
                None => false,
            });
        });
    }

    /// Reads the member's points on a thread; with `then`, a public share's result for offer `then` is made from them.
    /// Reads the member's points on a thread (Settings' line; the share buttons say what a share's own answer said).
    fn explorer_read_points(self: &Shared) {
        let ctl = self.clone();
        orbiters_core::threads::start("explorer-read-points", move || {
            if let Some(p) = ctl.account_api().and_then(|(api, token)| api.explorer(&token).ok()) {
                ctl.update(|st| st.explorer.points = Some(p));
            }
        });
    }

    /// A 3D picture was saved (`dir`): its two buttons are offered, in place of the last picture's.
    pub(super) fn explorer_offer(self: &Shared, dir: &Path) {
        let snap = self.view();
        let key = snap.settings.sessions_dir.join(dir.file_name().unwrap_or_default()).to_string_lossy().into_owned();
        let world_id = snap.vrchat.world.world_id.clone().unwrap_or_default();
        let server = if snap.settings.development { Server::Development } else { Server::Production };
        let would_earn = {
            let mut s = self.explorer.locked();
            s.public = None;
            s.people = None;
            s.listed(server, &world_id).map(|l| l.next_earns)
        };
        let stage = offer_stage(&key, &snap);
        let offer = Offer { id: offer_id(&key), key, world_id: world_id.clone(), would_earn, until_ms: now_ms() + OFFER_MS, public: Step::Idle, people: Step::Idle, stage, fresh: true, off_until_ms: 0 };
        self.update(|st| st.explorer.offer = Some(offer.clone()));
        if would_earn.is_none() && ex::is_world_id(&world_id) {
            self.explorer_look_up(server, world_id, false);
        }
    }

    /// What a surface asked, while it showed the member of `epoch`: what is shared is shared as them, or not at all.
    pub fn explorer_command(self: &Shared, command: Command, epoch: u64) {
        let shares = matches!(command, Command::SharePublic { .. } | Command::ShareCapture { .. } | Command::ShareTo { .. });
        let acting = self.n4n0.acting(epoch);
        if shares && acting.is_none() {
            return self.n4n0.refuse_other_identity();
        }
        let status = self.explorer_status();
        match command {
            Command::NoticeTake { .. } | Command::NoticeDismiss { .. } => {
                let account = account_key(&self.view());
                let pressed = {
                    let mut s = self.explorer.locked();
                    let told = s.told.get_or_insert_with(|| Told::read(&told_path()));
                    let pressed = notice_pressed(&command, status.notice.as_ref(), told, &account);
                    if pressed == Pressed::Closed {
                        told.write(&told_path());
                    }
                    pressed
                };
                if pressed != Pressed::Nothing {
                    self.update(|st| st.explorer.notice = None);
                }
                if pressed == Pressed::Take {
                    // The existing flow: a 3D picture once VRChat's camera is open (it waits for it, and says so).
                    self.n4n0_command(crate::ipc::N4n0Command::Photo3DWhenCamera { seconds: 3 });
                }
            }
            Command::NoticeOff { id } => self.notice_off(id),
            Command::NoticeSwitch { id } => self.notice_switch(id),
            Command::NoticePointed { id } => {
                let now = now_ms();
                self.update_if(|st| st.explorer.notice.as_mut().filter(|n| n.id == id).is_some_and(|n| n.pointed(now)));
            }
            Command::NoticeHeld { id } if status.notice.as_ref().is_some_and(|n| n.id == id && n.off) => {}
            Command::NoticeHeld { id } => {
                // Held behind a menu: its time starts again, up to HOLD_MAX after it came.
                let mut s = self.explorer.locked();
                let first = *s.held.get_or_insert_with(Instant::now);
                drop(s);
                if first.elapsed() < HOLD_MAX {
                    self.update_if(|st| match st.explorer.notice.as_mut().filter(|n| n.id == id) {
                        Some(n) => {
                            n.until_ms = now_ms() + n.for_ms;
                            true
                        }
                        None => false,
                    });
                }
            }
            Command::ShareHereDismiss { key } => {
                let id = offer_id(&key);
                self.explorer.locked().share_put_away.insert(id);
                self.update_if(|st| st.explorer.share_here.take_if(|h| offer_id(&h.key) == id).is_some());
            }
            Command::OfferPointed { offer } => {
                let until = now_ms() + OFFER_MS;
                self.update_if(|st| match st.explorer.offer.as_mut().filter(|o| o.id == offer && o.until_ms < until) {
                    Some(o) => {
                        o.until_ms = until;
                        true
                    }
                    None => false,
                });
            }
            Command::ShareCancel { offer, public } => {
                let Some(o) = status.offer.as_ref().filter(|o| o.id == offer) else { return };
                let step = if public { &o.public } else { &o.people };
                if !matches!(step, Step::Busy { making: true, .. }) || !self.menu_share_cancel(&o.key) {
                    return;
                }
                {
                    let mut s = self.explorer.locked();
                    if public {
                        s.public = None;
                    } else {
                        s.people = None;
                    }
                }
                self.update_if(|st| match st.explorer.offer.as_mut().filter(|o| o.id == offer) {
                    Some(o) => {
                        if public {
                            o.public = Step::Idle;
                        } else {
                            o.people = Step::Idle;
                        }
                        true
                    }
                    None => false,
                });
            }
            Command::OfferOff { offer } => {
                let mut pressed = false;
                self.update_if(|st| match st.explorer.offer.as_mut().filter(|o| o.id == offer && o.off_until_ms == 0) {
                    Some(o) => {
                        o.off_until_ms = now_ms() + OFF_SAID_MS;
                        pressed = true;
                        true
                    }
                    None => false,
                });
                if pressed {
                    self.update_settings(|s| s.explorer.capture_offers = false);
                    log_info!("the card of a 3D picture just taken turned off by its Don't ask again"); // i18n: not shown (a log's line)
                }
            }
            // Its card said that it is off: only the card goes, the picture stays offered beside VRChat's camera.
            Command::OfferDismiss { offer } if status.offer.as_ref().is_some_and(|o| o.id == offer && o.off_until_ms > 0) => {
                self.update(|st| {
                    if let Some(o) = st.explorer.offer.as_mut() {
                        o.off_until_ms = 1;
                    }
                });
            }
            Command::OfferDismiss { offer } => {
                if status.offer.as_ref().is_some_and(|o| o.id == offer && !o.busy()) {
                    self.update(|st| st.explorer.offer = None);
                }
            }
            Command::SharePublic { offer, confirmed } => self.explorer_share(offer, true, Vec::new(), confirmed, epoch),
            Command::ShareCapture { key, confirmed } => self.explorer_share_capture(key, confirmed, epoch),
            Command::ShareTo { offer, recipients } => self.explorer_share(offer, false, recipients, false, epoch),
        }
    }

    /// "Share 3D capture" (REQUEST18 3): the capture the tile offers now, and only it, becomes the offer (the one a picture
    /// just taken has, kept when it is that capture) and is shared publicly through it: the same question the first time,
    /// the same Photos & captures job, the same confirmation by Orbiters' answer. Not while another picture's share runs.
    fn explorer_share_capture(self: &Shared, key: String, confirmed: bool, epoch: u64) {
        let status = self.explorer_status();
        let Some(here) = status.share_here.filter(|h| offer_id(&h.key) == offer_id(&key)) else { return };
        let id = offer_id(&here.key);
        match status.offer.as_ref() {
            Some(o) if o.id == id => {}
            Some(o) if o.busy() => return,
            _ => {
                let would_earn = {
                    let mut s = self.explorer.locked();
                    s.public = None;
                    s.people = None;
                    let server = if self.view().settings.development { Server::Development } else { Server::Production };
                    s.listed(server, &here.world_id).map(|l| l.next_earns)
                };
                let offer = Offer { id, key: here.key.clone(), world_id: here.world_id.clone(), would_earn, until_ms: now_ms() + OFFER_MS, public: Step::Idle, people: Step::Idle, stage: offer_stage(&here.key, &self.view()), fresh: false, off_until_ms: 0 };
                self.update(|st| st.explorer.offer = Some(offer.clone()));
            }
        }
        // Pressed again: what it said last goes.
        self.update_if(|st| match st.explorer.share_here.as_mut().filter(|h| h.last.is_some()) {
            Some(h) => {
                h.last = None;
                true
            }
            None => false,
        });
        self.explorer_share(id, true, Vec::new(), confirmed, epoch);
    }

    /// What "Share 3D capture" offers, looked for again (on a thread) when the world, the account, a capture being made or
    /// a share's end changed, and every five minutes; gone at once out of a world, signed out, or in another world.
    fn explorer_share_here(self: &Shared, s: &mut ExplorerState, snap: &crate::state::Snapshot, account: &str) {
        // Only once arrived: nothing world-triggered comes during a load.
        let world = s.here.as_ref().filter(|h| h.arrived.is_some()).map(|h| h.world.clone()).filter(|_| !account.is_empty());
        let shown = snap.explorer.share_here.as_ref();
        if shown.is_some_and(|h| Some(&h.world_id) != world.as_ref() || s.shared_worlds.contains(&h.world_id)) {
            self.update(|st| st.explorer.share_here = None);
        }
        let Some(world) = world else {
            s.share_scan = None;
            return;
        };
        let ended = snap.capture_shares.iter().filter(|j| j.outcome.is_some()).count();
        let why = format!("{world} {account} {} {:?} {:?} {ended}", snap.settings.development, snap.capture.session_dir, snap.capture.state); // i18n: not shown (a key)
        if s.share_scan.as_ref().is_some_and(|(was, at)| *was == why && at.elapsed() < Duration::from_secs(5 * 60)) {
            return;
        }
        s.share_scan = Some((why, Instant::now()));
        let public_now = s.shared_worlds.contains(&world);
        let server = if snap.settings.development { Server::Development } else { Server::Production };
        let sessions_dir = snap.settings.sessions_dir.clone();
        let ctl = self.clone();
        std::thread::Builder::new().name("share-here".into()).spawn(move || {
            let uploads = crate::controller::shares::uploads(server);
            let found = share_here(&world, &captures_of(&sessions_dir, &world, &uploads), public_now);
            // Still in that world: else the next look is under way. One put away by its cross is not offered again.
            let (here, found) = {
                let s = ctl.explorer.locked();
                (s.here.as_ref().filter(|h| h.arrived.is_some()).map(|h| h.world.clone()), found.filter(|f| !s.share_put_away.contains(&offer_id(&f.key))))
            };
            if here.as_deref() != Some(world.as_str()) {
                return;
            }
            ctl.update_if(|st| {
                // The same capture keeps what its last share said.
                let found = found.clone().map(|mut f| {
                    f.last = st.explorer.share_here.as_ref().filter(|h| offer_id(&h.key) == offer_id(&f.key)).and_then(|h| h.last.clone());
                    f
                });
                if st.explorer.share_here == found {
                    return false;
                }
                st.explorer.share_here = found;
                true
            });
        }).or_log("a thread could not be started");
    }

    fn explorer_share(self: &Shared, offer: u64, public: bool, recipients: Vec<(String, String)>, confirmed: bool, epoch: u64) {
        let Some(o) = self.explorer_status().offer.filter(|o| o.id == offer) else { return };
        let step = if public { &o.public } else { &o.people };
        // One share of a picture at a time (N4N0's menu keeps one ask per capture); a public one done stays done.
        if o.busy() || (public && matches!(step, Step::Done(_))) {
            return;
        }
        // Public and irreversible in practice: asked once, the first time.
        let settings = self.settings();
        if public && !settings.explorer.public_confirmed {
            if !confirmed {
                return;
            }
            let mut changed = settings.clone();
            changed.explorer.public_confirmed = true;
            self.save_settings(changed);
        }
        if !public && recipients.is_empty() {
            return;
        }
        let set = move |st: &mut crate::state::Snapshot, step: Step| {
            if let Some(o) = st.explorer.offer.as_mut().filter(|o| o.id == offer) {
                if public {
                    o.public = step;
                } else {
                    o.people = step;
                }
                o.until_ms = o.until_ms.max(now_ms() + OFFER_MS);
            }
        };
        self.update(|st| set(st, Step::Busy { making: false, sent: None }));
        let ctl = self.clone();
        let key = o.key.clone();
        orbiters_core::threads::start("explorer-share", move || {
            let ask = orbiters_n4n0_core::captures::ShareAsk {
                key: key.clone(),
                public,
                recipients: recipients.iter().map(|(id, name)| orbiters_n4n0_core::captures::Friend { id: id.clone(), name: name.clone() }).collect(),
                acknowledge_explicit: false,
                ..Default::default()
            };
            let ask_again = ask.clone();
            match ctl.menu_capture_share(ask, epoch) {
                Ok(()) => {
                    let asked = Asked { public, people: recipients.iter().map(|r| r.0.clone()).collect(), since: Instant::now(), ask: ask_again, epoch, retried: false, retry_at: None, skip_job: None };
                    let mut s = ctl.explorer.locked();
                    if public {
                        s.public = Some(asked);
                    } else {
                        s.people = Some(asked);
                    }
                }
                Err(message) => ctl.update(|st| set(st, Step::Failed(message.clone()))),
            }
        });
    }

    /// Where the offer's shares stand, from N4N0's menu's asks and Photos & captures' jobs; a share confirmed by Orbiters'
    /// answer only.
    fn explorer_follow_shares(self: &Shared, s: &mut ExplorerState, snap: &crate::state::Snapshot) {
        let Some(offer) = snap.explorer.offer.as_ref() else { return };
        for public in [true, false] {
            let Some(asked) = (if public { s.public.as_mut() } else { s.people.as_mut() }) else { continue };
            // Asked again once after "not ready": when its moment comes, on a thread (it lists the computer's captures).
            if let Some(at) = asked.retry_at {
                if Instant::now() >= at {
                    asked.retry_at = None;
                    asked.since = Instant::now();
                    let (ctl, ask, id, epoch) = (self.clone(), asked.ask.clone(), offer.id, asked.epoch);
                    orbiters_core::threads::start("explorer-follow-shares", move || {
                        if let Err(message) = ctl.menu_capture_share(ask, epoch) {
                            ctl.update(|st| {
                                if let Some(o) = st.explorer.offer.as_mut().filter(|o| o.id == id) {
                                    if public {
                                        o.public = Step::Failed(message.clone());
                                    } else {
                                        o.people = Step::Failed(message.clone());
                                    }
                                }
                            });
                        }
                    });
                }
                continue;
            }
            let state = self.menu_share_state(&offer.key);
            let state = match state {
                Some(super::menu_shares::AskState::Job(id)) if asked.skip_job.as_ref() == Some(&id) => None,
                other => other,
            };
            let step = match state {
                Some(super::menu_shares::AskState::Waiting) => Step::Busy { making: true, sent: None },
                Some(super::menu_shares::AskState::Failed(message)) => Step::Failed(message),
                Some(super::menu_shares::AskState::Job(id)) => match snap.capture_shares.iter().find(|j| j.id == id) {
                    None | Some(ShareJob { outcome: None, .. }) => {
                        let sent = snap.capture_shares.iter().find(|j| j.id == id).and_then(|j| match j.stage {
                            crate::controller::shares::Stage::Sending { sent, total } if total > 0 => Some(sent as f32 / total as f32),
                            _ => None,
                        });
                        Step::Busy { making: false, sent }
                    }
                    Some(ShareJob { outcome: Some(outcome), refused, .. }) => match after_refusal(*refused, asked.retried) {
                        AfterRefusal::AsAnswered => verified(outcome, public, &asked.people, offer.would_earn),
                        AfterRefusal::Limited => Step::Limited,
                        AfterRefusal::NotReady => Step::Failed(tr(NOT_READY).into()),
                        AfterRefusal::RetryOnce => {
                            asked.retried = true;
                            asked.retry_at = Some(Instant::now() + RETRY_AFTER);
                            asked.skip_job = Some(id.clone());
                            Step::Busy { making: false, sent: None }
                        }
                    },
                },
                None if asked.since.elapsed() < Duration::from_secs(10) || asked.skip_job.is_some() && asked.since.elapsed() < Duration::from_secs(30) => Step::Busy { making: false, sent: None },
                None => Step::Failed(tr("The share did not start: try again from Photos & captures").into()),
            };
            // A public share Orbiters confirmed: its points are the member's now, and a toast says what it earned (the
            // buttons may be gone before it is read).
            if let (true, Step::Done(done)) = (public, &step) {
                if let Some(after) = done.after.clone() {
                    self.update(|st| st.explorer.points = Some(after.clone()));
                }
                self.notify(super::NoticeKind::Success, result_words(done));
            }
            {
                {
                    let finished = matches!(step, Step::Done(_) | Step::Failed(_) | Step::Explicit | Step::Limited);
                    let id = offer.id;
                    self.update_if(|st| match st.explorer.offer.as_mut().filter(|o| o.id == id) {
                        Some(o) => {
                            let slot = if public { &mut o.public } else { &mut o.people };
                            if *slot == step {
                                return false;
                            }
                            *slot = step.clone();
                            if finished {
                                o.until_ms = now_ms() + RESULT_MS;
                            }
                            true
                        }
                        None => false,
                    });
                    if finished {
                        if public {
                            s.public = None;
                        } else {
                            s.people = None;
                        }
                    }
                    // "Share 3D capture" for this capture: gone once it is public, else it says how it ended.
                    if public && finished {
                        if matches!(step, Step::Done(_)) {
                            s.shared_worlds.insert(offer.world_id.clone());
                        }
                        let (key, done) = (offer.key.clone(), matches!(step, Step::Done(_)));
                        self.update_if(|st| {
                            if !st.explorer.share_here.as_ref().is_some_and(|h| offer_id(&h.key) == offer_id(&key)) {
                                return false;
                            }
                            if done {
                                st.explorer.share_here = None;
                            } else if let Some(h) = st.explorer.share_here.as_mut() {
                                h.last = Some(step.clone());
                            }
                            true
                        });
                    }
                }
            }
        }
    }
}

/// What a share job's outcome is, believed only as far as Orbiters' answer shows it: public, its id there, the friends
/// asked among its grants (verify-core 4: a 2xx without them is no success).
pub fn verified(outcome: &Outcome, public: bool, people: &[String], would: Option<f64>) -> Step {
    use orbiters_core::shares::Shared;
    match outcome {
        Outcome::Shared(Shared::Item { item, explorer }) if item.id != 0 && (!public || item.public) => {
            let missing = people.iter().filter(|p| !item.grants.iter().any(|g| &g.vrchat_user_id == *p)).count();
            if public {
                // What THIS share's answer says it earned; none when it says nothing (the share stands, said without points).
                let mut done = Done { people: 0, earned: None, nothing: None, after: None, reached: None };
                if let Some(e) = explorer.as_ref() {
                    done.earned = e.earned.map(|x| (x * 2.0).round() / 2.0);
                    done.after = Some(e.standing());
                    done.reached = e.title_reached.clone();
                    if done.earned == Some(0.0) {
                        done.nothing = Some(why_nothing(would, false));
                    }
                }
                Step::Done(done)
            } else if missing == 0 {
                Step::Done(Done { people: people.len() as u32, earned: None, nothing: None, after: None, reached: None })
            } else {
                Step::Failed(tr("Orbiters did not confirm who sees it: look in Photos & captures").into())
            }
        }
        Outcome::Shared(Shared::Item { .. }) => Step::Failed(tr("Orbiters did not confirm the share: look in Photos & captures").into()),
        Outcome::Shared(Shared::Request { .. }) => Step::Failed(tr("It went as a request: look in Photos & captures").into()),
        Outcome::Failed { explicit: true, .. } => Step::Explicit,
        Outcome::Failed { message, .. } => Step::Failed(message.clone()),
        _ => Step::Failed(tr("Orbiters did not confirm the share: look in Photos & captures").into()),
    }
}

/// Who is signed in, as the told worlds are kept by: empty when nobody.
fn account_key(snap: &crate::state::Snapshot) -> String {
    match &snap.account.state {
        crate::state::AccountState::SignedIn { username } => username.clone(),
        crate::state::AccountState::Offline { username: Some(u) } | crate::state::AccountState::Checking { username: Some(u) } => u.clone(),
        _ => String::new(),
    }
}

pub const SHARED_PUBLICLY: &str = mark("Shared publicly");
pub const EARNED_ONE: &str = mark("+1 Explorer point");
pub const EARNED_SOME: &str = mark("+{points} Explorer points");
pub const NONE_WORLD_FULL: &str = mark("No points: this world already has three public 3D pictures");
pub const NONE_SHARED_BEFORE: &str = mark("No points: this picture was shared publicly before");
pub const NONE_UNKNOWN: &str = mark("No new points this time");
pub const ONE_POINT: &str = mark("1 point");
pub const POINTS: &str = mark("{points} points");
pub const TO_NEXT: &str = mark("{remaining} to {title}");
pub const NEW_TITLE: &str = mark("New title: {title}");

/// What one share earned, in words: "+1 Explorer point", "+0.5 Explorer points", or why nothing.
pub fn earned_words(done: &Done) -> Option<String> {
    match (done.earned, done.nothing) {
        (Some(e), _) if e == 1.0 => Some(tr(EARNED_ONE).into()),
        (Some(e), _) if e > 0.0 => Some(tr!("+{points} Explorer points", points = orbiters_ui::format::points(e))),
        (_, Some(Nothing::WorldHasThree)) => Some(tr(NONE_WORLD_FULL).into()),
        (_, Some(Nothing::SharedBefore)) => Some(tr(NONE_SHARED_BEFORE).into()),
        (_, Some(Nothing::Unknown)) => Some(tr(NONE_UNKNOWN).into()),
        _ => None,
    }
}

/// A total of points in words: "1 point", "12.5 points", "-1 points".
pub fn points_words(points: f64) -> String {
    if (points - 1.0).abs() < 1e-9 {
        tr(ONE_POINT).into()
    } else {
        tr!("{points} points", points = orbiters_ui::format::points(points))
    }
}

/// A title's name in the language now, by its stable key (the server's name when the key is not one of these).
pub fn title_name(title: &Title) -> String {
    let english = match title.key.as_str() {
        "explorer" => mark("Explorer"),
        "navigator" => mark("Navigator"),
        "discoverer" => mark("Discoverer"),
        "marcoPolo" => mark("Marco polo"),
        "multiverseTraveler" => mark("Multiverse traveler"),
        _ => return title.name.clone(),
    };
    tr(english).into()
}

/// Where the member stands, in words: "12.5 points · 37.5 to Navigator", or the title at the top.
pub fn standing_words(e: &Explorer) -> String {
    let total = points_words(e.points);
    match (e.next_title(), e.title.as_ref()) {
        (Some(next), _) => {
            let title = Title { key: next.key.clone(), points: next.points, name: next.name.clone() };
            format!("{total} · {}", tr!("{remaining} to {title}", remaining = orbiters_ui::format::points(next.remaining), title = title_name(&title)))
        }
        (None, Some(t)) => format!("{total} · {}", title_name(t)),
        (None, None) => total,
    }
}

/// The toast after a public share (the buttons may be gone by then).
pub fn result_words(done: &Done) -> String {
    let mut words = vec![tr(SHARED_PUBLICLY).to_string()];
    words.extend(earned_words(done));
    if let Some(t) = done.reached.as_ref() {
        words.push(tr!("New title: {title}", title = title_name(t)));
    } else if let Some(after) = done.after.as_ref() {
        words.push(standing_words(after));
    }
    words.join(" · ")
}

/// "Don't show again" on the notice `up` (batch 1215, tested alone): when it is the notice pressed (`id`), these cards go off in
/// `settings` (the one value Settings' "Worlds without a 3D picture" switch shows and edits) and the card says where to turn them
/// back on, from `now_ms`. Says whether it was that notice.
pub fn turn_notices_off(settings: &mut orbiters_core::settings::Settings, up: Option<&mut WorldNotice>, id: u64, now_ms: u64) -> bool {
    let Some(notice) = up.filter(|n| n.id == id && !n.off) else { return false };
    settings.explorer.world_notices = false;
    notice.turned_off(now_ms);
    true
}

impl super::Controller {
    /// "Don't show again" pressed on notice `id`: the settings' switch off (written as any change of it is), the card saying so.
    pub(super) fn notice_off(self: &Shared, id: u64) {
        let mut pressed = None;
        self.update_if(|st| match st.explorer.notice.clone() {
            Some(mut n) if n.id == id && !n.off => {
                n.turned_off(now_ms());
                pressed = Some(n.world_id.clone());
                st.explorer.notice = Some(n);
                true
            }
            _ => false,
        });
        if pressed.is_some() {
            self.update_settings(|s| s.explorer.world_notices = false);
            log_info!("world notices turned off by the card's Don't show again"); // i18n: not shown (a log's line)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::shares::{Grant, Item, ShareRequest, Shared};

    const S: Duration = Duration::from_secs(1);
    const NOTHING: InTheWay = InTheWay { recording: false, call: false, camera_open: false, menu_open: false };

    /// Once per world, after the settling time, never within the quiet time of the last, never with something in the
    /// way (it waits, then lets go), never with the switch off.
    /// VRChat's log lines as VRChat writes them (made-up ids and names).
    fn log(lines: &[&str]) -> String {
        lines.iter().map(|l| format!("2026.12.03 21:04:{:02} Debug      -  {l}", 10)).collect::<Vec<_>>().join("\n")
    }

    const PARK: &str = "wrld_11111111-2222-4333-8444-555555555555";
    const CAFE: &str = "wrld_66666666-7777-4888-9999-aaaaaaaaaaaa";

    /// A snapshot of one VRChat running, its own log read up to `travels` (as the launcher's reader read it), VRChat's main log at `world`.
    fn snap_with(travels: orbiters_core::vrchat_log::Travels, world: orbiters_core::vrchat_log::WorldState) -> crate::state::Snapshot {
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.vrchat.running = true;
        snap.vrchat.runs = vec![crate::state::VrchatRunShown { pid: 7, target: true, travels, ..Default::default() }];
        snap.vrchat.world = world.into();
        snap
    }

    /// Batch 1201 B round 3 (Enzo: "I got a 'No 3D picture yet' popup before the world even finished to load. Wait for the user to arrive
    /// in the world"), on recorded log sequences: a join is followed, but nothing counts until VRChat's log says the player entered the
    /// room; then [`SETTLE`] (2 s) and the notice may come; a second join before that starts over (another world, or the same world's
    /// other instance), and leaving the room for it takes the arrival back.
    #[test]
    fn the_notice_waits_for_the_arrival_not_the_join() {
        use orbiters_core::vrchat_log::{Travels, WorldState};
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut travels = Travels::default();
        travels.read(&log(&["[Behaviour] Entering Room: Sample Park", &format!("[Behaviour] Joining {PARK}:4021~region(eu)"), "[Behaviour] Joining or Creating Room: Sample Park"]));
        let joined = join_now(&snap_with(travels.clone(), WorldState::default())).expect("a join");
        assert_eq!((joined.world.as_str(), joined.entered), (PARK, Some(false)));
        assert!(loading(&snap_with(travels.clone(), WorldState::default())), "loading: nothing world-triggered shows");
        // A minute of loading: no arrival, so no notice (it would have come at 25 s from the join before).
        assert_eq!(arrival(&joined, at(0), at(60), None), None);
        assert_eq!(decide(true, false, Duration::ZERO, None, NOTHING, Duration::ZERO), Decision::Wait);
        // In the room: arrived now; the notice may come SETTLE later, not on the first frame.
        travels.read(&log(&["[Behaviour] Finished entering world.", "[Behaviour] Initialized PlayerAPI \"Sample Name\" is local"]));
        let entered = join_now(&snap_with(travels.clone(), WorldState::default())).unwrap();
        assert_eq!(entered.entered, Some(true));
        assert!(!loading(&snap_with(travels.clone(), WorldState::default())));
        let arrived = arrival(&entered, at(0), at(61), None).expect("arrived");
        assert_eq!(arrived, at(61));
        assert_eq!(arrival(&entered, at(0), at(70), Some(arrived)), Some(arrived), "kept until a new join");
        assert_eq!(decide(true, false, at(62).duration_since(arrived) - Duration::from_millis(1), None, NOTHING, Duration::ZERO), Decision::Wait, "the first frames");
        assert_eq!(decide(true, false, at(63).duration_since(arrived), None, NOTHING, Duration::ZERO), Decision::Show);
        assert!(SETTLE >= Duration::from_secs(1) && SETTLE <= Duration::from_secs(3));
        // Travelling on: leaving the room and a second join are another join (the key changes), not arrived.
        travels.read(&log(&["[Behaviour] OnLeftRoom", "[Behaviour] Entering Room: Sample Cafe", &format!("[Behaviour] Joining {CAFE}:88~region(us)")]));
        let next = join_now(&snap_with(travels.clone(), WorldState::default())).unwrap();
        assert_ne!((next.place.clone(), next.joins), (entered.place.clone(), entered.joins), "a new join: what was pending for the park goes");
        assert_eq!((next.world.as_str(), next.entered), (CAFE, Some(false)));
        assert_eq!(arrival(&next, at(70), at(71), None), None);
        // The same world again (another instance, or the same one rejoined) is a new join too.
        travels.read(&log(&[&format!("[Behaviour] Joining {CAFE}:88~region(us)")]));
        assert_ne!(join_now(&snap_with(travels.clone(), WorldState::default())).unwrap().joins, next.joins);
    }

    /// Batch 1201 B round 3: where the launcher's reader has not read that VRChat's log, the arrival is VRChat's main log's word, or
    /// [`UNREAD_ARRIVAL`] after the join: never at once.
    #[test]
    fn an_unread_log_waits_a_safe_time_after_the_join() {
        use orbiters_core::vrchat_log::{Travels, WorldState};
        let t0 = Instant::now();
        let world = WorldState { world_id: Some(PARK.into()), instance: Some("4021~region(eu)".into()), in_world: true, ..Default::default() };
        let join = join_now(&snap_with(Travels::default(), world.clone())).expect("the main log's join");
        assert_eq!((join.world.as_str(), join.entered), (PARK, None));
        assert!(!loading(&snap_with(Travels::default(), world.clone())), "unknown is not loading");
        assert_eq!(arrival(&join, t0, t0 + Duration::from_secs(5), None), None, "not at once");
        assert_eq!(arrival(&join, t0, t0 + UNREAD_ARRIVAL, None), Some(t0 + UNREAD_ARRIVAL));
        assert!(UNREAD_ARRIVAL >= Duration::from_secs(30));
        // The main log says the local player is in: that is the arrival.
        let arrived = WorldState { arrived: true, ..world };
        let join = join_now(&snap_with(Travels::default(), arrived)).unwrap();
        assert_eq!(arrival(&join, t0, t0 + Duration::from_secs(5), None), Some(t0 + Duration::from_secs(5)));
        // No VRChat: no join.
        let mut off = snap_with(Travels::default(), WorldState::default());
        off.vrchat.running = false;
        assert_eq!(join_now(&off), None);
    }

    #[test]
    fn the_notice_comes_once_per_world_and_keeps_its_quiet() {
        let settled = SETTLE + S;
        assert_eq!(decide(true, false, settled, None, NOTHING, Duration::ZERO), Decision::Show);
        assert_eq!(decide(true, false, SETTLE - S, None, NOTHING, Duration::ZERO), Decision::Wait, "just arrived");
        assert_eq!(decide(true, true, settled, None, NOTHING, Duration::ZERO), Decision::Drop, "told about this world already");
        assert_eq!(decide(false, false, settled, None, NOTHING, Duration::ZERO), Decision::Drop, "switched off");
        assert_eq!(decide(true, false, settled, Some(QUIET - S), NOTHING, Duration::ZERO), Decision::Wait, "too soon after the last");
        assert_eq!(decide(true, false, settled, Some(QUIET + S), NOTHING, Duration::ZERO), Decision::Show);
        for way in [
            InTheWay { recording: true, ..NOTHING },
            InTheWay { call: true, ..NOTHING },
            InTheWay { camera_open: true, ..NOTHING },
            InTheWay { menu_open: true, ..NOTHING },
        ] {
            assert_eq!(decide(true, false, settled, None, way, Duration::ZERO), Decision::Wait, "{way:?}");
            assert_eq!(decide(true, false, settled, None, way, HOLD_MAX + S), Decision::Drop, "{way:?}: not on this visit");
        }
    }

    /// The worlds told about are kept on disk per account, and one account's are not another's.
    #[test]
    fn worlds_told_are_remembered_per_account() {
        let dir = std::env::temp_dir().join(format!("orbiters-explorer-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("explorer-worlds.json");
        let mut told = Told::read(&path);
        assert!(!told.has("ada", "wrld_a"));
        told.add("ada", "wrld_a");
        told.add("ada", "wrld_a");
        told.write(&path);
        let again = Told::read(&path);
        assert!(again.has("ada", "wrld_a") && !again.has("bram", "wrld_a") && !again.has("ada", "wrld_b"));
        assert_eq!(again.accounts["ada"].len(), 1);
        let mut many = Told::default();
        for i in 0..REMEMBERED + 3 {
            many.add("ada", &format!("wrld_{i}"));
        }
        assert!(!many.has("ada", "wrld_0") && many.has("ada", &format!("wrld_{}", REMEMBERED + 2)), "the oldest go first");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Request20: the cross closes the notice for that world for good (kept on disk with the worlds told, per account):
    /// on the next visit there it does not come; another world's still does. A press for another notice does nothing.
    #[test]
    fn closing_the_notice_keeps_that_world_quiet_and_only_that_world() {
        let dir = std::env::temp_dir().join(format!("orbiters-explorer-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("explorer-worlds.json");
        let notice = WorldNotice { id: 4, world_id: "wrld_a".into(), world_name: "A".into(), earns: None, until_ms: u64::MAX, for_ms: NOTICE_MS, switch: None, off: false };
        let mut told = Told::read(&path);
        assert_eq!(notice_pressed(&Command::NoticeDismiss { id: 3 }, Some(&notice), &mut told, "ada"), Pressed::Nothing, "another notice's cross");
        assert_eq!(notice_pressed(&Command::NoticeDismiss { id: 4 }, None, &mut told, "ada"), Pressed::Nothing, "it went already");
        assert!(!told.has("ada", "wrld_a"));
        assert_eq!(notice_pressed(&Command::NoticeDismiss { id: 4 }, Some(&notice), &mut told, "ada"), Pressed::Closed);
        told.write(&path);
        let again = Told::read(&path);
        assert!(again.has("ada", "wrld_a"), "remembered on disk");
        assert!(!again.has("ada", "wrld_b") && !again.has("bram", "wrld_a"), "that world, that account only");
        let settled = SETTLE + S;
        assert_eq!(decide(true, again.has("ada", "wrld_a"), settled, None, NOTHING, Duration::ZERO), Decision::Drop, "the next visit there: nothing");
        assert_eq!(decide(true, again.has("ada", "wrld_b"), settled, None, NOTHING, Duration::ZERO), Decision::Show, "another world: it comes");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Request20: a press on the card itself still takes a 3D picture (the controller then asks N4N0's flow for one, which
    /// waits for VRChat's camera); a press for a notice no longer up does not.
    #[test]
    fn the_press_on_the_notice_takes_a_3d_picture() {
        let notice = WorldNotice { id: 9, world_id: "wrld_a".into(), world_name: "A".into(), earns: Some(1.0), until_ms: u64::MAX, for_ms: NOTICE_MS, switch: None, off: false };
        let mut told = Told::default();
        assert_eq!(notice_pressed(&Command::NoticeTake { id: 9 }, Some(&notice), &mut told, "ada"), Pressed::Take);
        assert_eq!(notice_pressed(&Command::NoticeTake { id: 8 }, Some(&notice), &mut told, "ada"), Pressed::Nothing);
        assert_eq!(notice_pressed(&Command::NoticeTake { id: 9 }, None, &mut told, "ada"), Pressed::Nothing);
        assert_eq!(notice_pressed(&Command::NoticeHeld { id: 9 }, Some(&notice), &mut told, "ada"), Pressed::Nothing);
    }

    /// Batch 1201 B (Enzo: "if the user is pointing at it, it resets the countdown for it to disappear, so it doesn't disappear
    /// while he was about to click on it"): pointed at, its whole time starts again from now, shown whole at once even half way
    /// through its fade out, its fade in left where it was; never shortened; a notice already gone is not brought back. Not a
    /// press: nothing is taken, nothing told.
    #[test]
    fn pointing_at_the_notice_gives_it_its_whole_time_again() {
        let came = 1_000_000;
        let mut n = WorldNotice { id: 9, world_id: "wrld_a".into(), world_name: "A".into(), earns: None, until_ms: came + NOTICE_MS, for_ms: NOTICE_MS, switch: None, off: false };
        // Half way through its fade out, pointed at.
        let late = came + NOTICE_MS - crate::world_notice::FADE_OUT_MS / 2;
        assert!(crate::world_notice::opacity(&n, late) < 0.6);
        assert!(n.pointed(late));
        assert_eq!(n.until_ms, late + NOTICE_MS, "its whole time from now");
        assert_eq!(n.until_ms - n.for_ms, came, "its fade in where it was");
        assert_eq!(crate::world_notice::opacity(&n, late), 1.0, "whole at once");
        assert!(n.up(late + NOTICE_MS - 1), "still up just before its new end");
        // Pointed at again a moment later: a little more; at the same moment: nothing changes.
        assert!(!n.pointed(late), "said twice at once: nothing to change");
        assert!(n.pointed(late + 1_000) && n.until_ms == late + 1_000 + NOTICE_MS);
        // Never shortened: a notice kept longer (its avatar switch) keeps its time.
        let mut long = WorldNotice { until_ms: came + 60_000, for_ms: 60_000, ..n.clone() };
        assert!(!long.pointed(came + 1_000) && long.until_ms == came + 60_000);
        // Gone: not brought back.
        let mut gone = WorldNotice { until_ms: came + NOTICE_MS, for_ms: NOTICE_MS, ..n.clone() };
        assert!(!gone.pointed(came + NOTICE_MS) && !gone.up(came + NOTICE_MS));
        // Not a press.
        let mut told = Told::default();
        assert_eq!(notice_pressed(&Command::NoticePointed { id: 9 }, Some(&n), &mut told, "ada"), Pressed::Nothing);
        assert!(!told.has("ada", "wrld_a"));
    }

    /// Batch 1215 (Enzo: 'add a button "don't show again"'): its press turns these cards off with the very value Settings' switch shows
    /// and edits, written with the settings (it survives a restart), and from then nothing more comes, in any world; the switch
    /// turned back on brings them back. A press for another card, or a second one, changes nothing.
    #[test]
    fn dont_show_again_turns_the_cards_off_for_good() {
        use orbiters_core::settings::Settings;
        let mut settings = Settings::default();
        assert!(settings.explorer.world_notices, "on by default");
        let mut n = WorldNotice { id: 9, world_id: "wrld_a".into(), world_name: "A".into(), earns: None, until_ms: 1_000 + NOTICE_MS, for_ms: NOTICE_MS, switch: None, off: false };
        assert!(!turn_notices_off(&mut settings, Some(&mut n), 8, 2_000), "another card's press");
        assert!(!turn_notices_off(&mut settings, None, 9, 2_000), "gone already");
        assert!(settings.explorer.world_notices);
        assert!(turn_notices_off(&mut settings, Some(&mut n), 9, 2_000));
        assert!(!settings.explorer.world_notices && n.off && n.until_ms == 2_000 + OFF_SAID_MS);
        assert!(!turn_notices_off(&mut settings, Some(&mut n), 9, 2_500), "pressed twice: once");
        // Written and read back, as at the next start.
        let dir = std::env::temp_dir().join(format!("orbiters-notices-off-{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        settings.save_to(&path).unwrap();
        let again = Settings::load_from(&path);
        assert!(!again.explorer.world_notices, "still off after a restart");
        // Nothing comes any more, in any world, whatever else allows it.
        for told in [false, true] {
            assert_eq!(decide(again.explorer.world_notices, told, SETTLE * 10, None, InTheWay::default(), Duration::ZERO), Decision::Drop);
        }
        // Settings' switch is the same value: turned back on there, they come again.
        let (back, rejected) = again.patched(&serde_json::json!({ "explorer": { "world_notices": true } }));
        assert!(rejected.is_empty() && back.explorer.world_notices);
        assert_eq!(decide(back.explorer.world_notices, false, SETTLE * 10, None, InTheWay::default(), Duration::ZERO), Decision::Show);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn item(id: u64, public: bool, grants: &[&str]) -> Item {
        Item {
            id,
            public,
            mine: true,
            grants: grants.iter().map(|g| Grant { vrchat_user_id: (*g).into(), ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    /// A share is done only when Orbiters' answer shows it (verify-core 4): an empty 2xx, a public share answered
    /// private, a grant missing, a request instead are no success.
    #[test]
    fn a_share_is_done_only_when_the_answer_shows_it() {
        let done = |o: Outcome, public, people: &[&str]| verified(&o, public, &people.iter().map(|p| p.to_string()).collect::<Vec<_>>(), Some(1.0));
        assert!(matches!(done(Outcome::Shared(Shared::Item { explorer: None, item: item(5, true, &[]) }), true, &[]), Step::Done(_)));
        assert!(matches!(done(Outcome::Shared(Shared::Item { explorer: None, item: item(0, true, &[]) }), true, &[]), Step::Failed(_)), "{{\"item\":{{}}}}");
        assert!(matches!(done(Outcome::Shared(Shared::Item { explorer: None, item: item(5, false, &[]) }), true, &[]), Step::Failed(_)), "not public");
        assert!(matches!(done(Outcome::Shared(Shared::Item { explorer: None, item: item(5, false, &["usr_a", "usr_b"]) }), false, &["usr_a", "usr_b"]), Step::Done(Done { people: 2, .. })));
        assert!(matches!(done(Outcome::Shared(Shared::Item { explorer: None, item: item(5, false, &["usr_a"]) }), false, &["usr_a", "usr_b"]), Step::Failed(_)), "a grant missing");
        assert!(matches!(done(Outcome::Shared(Shared::Request { request: ShareRequest::default() }), true, &[]), Step::Failed(_)));
        assert_eq!(done(Outcome::Failed { message: "Sign in".into(), explicit: false }, true, &[]), Step::Failed("Sign in".into()));
        assert_eq!(done(Outcome::Failed { message: String::new(), explicit: true }, true, &[]), Step::Explicit);
    }

    /// One answer each from a server on this computer.
    fn serve(answers: Vec<(u16, &'static str)>) -> orbiters_core::account::Api {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = orbiters_core::account::Api::at(&format!("http://{}", listener.local_addr().unwrap()));
        std::thread::spawn(move || {
            for (status, body) in answers {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut buf = [0u8; 8192];
                let mut got = Vec::new();
                // The head, then the body its length says.
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if got.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                let reply = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        api
    }

    const ITEM: &str = r#"{"type":"capture","id":5,"public":true,"mine":true,"canShare":true,"grants":[],"world":{"id":"wrld_x","name":"W"},"owner":{"id":1,"name":"o"},"createdAt":"2026-11-19T00:00:00Z"}"#;

    fn answer(item: &str, explorer: Option<(i64, i64, Option<i64>, Option<&str>, Option<(&str, u32)>)>) -> &'static str {
        let explorer = explorer.map_or("null".to_string(), |(half, earned_half, before_half, reached, next)| {
            let points = half as f64 / 2.0;
            let title = if points >= 10.0 { r#"{"key":"explorer","points":10,"name":"Explorer"}"# } else { "null" };
            let reached = reached.map_or("null".to_string(), |k| format!(r#"{{"key":"{k}","points":10,"name":"{k}"}}"#));
            let next = next.map_or("null".to_string(), |(k, p)| format!(r#"{{"key":"{k}","points":{p},"name":"{k}","remaining":{}}}"#, p as f64 - points));
            let before = before_half.map_or("null".to_string(), |b| (b as f64 / 2.0).to_string());
            format!(r#"{{"points":{points},"halfPoints":{half},"title":{title},"next":{next},"titles":[],"before":{before},"earned":{},"titleReached":{reached}}}"#, earned_half as f64 / 2.0)
        });
        Box::leak(format!(r#"{{"item":{item},"explorer":{explorer}}}"#).into_boxed_str())
    }

    fn share(api: &orbiters_core::account::Api) -> anyhow::Result<Shared> {
        let request = orbiters_core::shares::Share { public: true, recipients: Vec::new(), acknowledge_explicit: false, message: String::new() };
        api.share_capture("t", orbiters_core::shares::Kind::Capture, 5, &request)
    }

    /// What a public share earned is what ITS answer says, against a server: a first picture of a world reaching
    /// Explorer, a half point, a world with three (nothing, and why), a total below zero, an answer whose points could not
    /// be read (done, said without points), a refusal, an empty 2xx.
    #[test]
    fn a_public_share_says_what_its_own_answer_earned() {
        let api = serve(vec![
            (200, answer(ITEM, Some((21, 2, Some(19), Some("explorer"), Some(("navigator", 50)))))),
            (200, answer(ITEM, Some((25, 1, Some(24), None, Some(("navigator", 50)))))),
            (200, answer(ITEM, Some((-2, 0, Some(-2), None, Some(("explorer", 10)))))),
            (200, answer(ITEM, None)),
            (403, r#"{"error":"Sign in to Orbiters in Settings first."}"#),
            (200, r#"{"item":{}}"#),
        ]);
        let step = |r: anyhow::Result<Shared>, would| match r {
            Ok(shared) => verified(&Outcome::Shared(shared), true, &[], would),
            Err(e) => verified(&Outcome::Failed { message: e.to_string(), explicit: false }, true, &[], would),
        };
        let Step::Done(first) = step(share(&api), Some(1.0)) else { panic!("first") };
        assert_eq!((first.earned, first.reached.as_ref().map(|t| t.key.as_str()), first.after.as_ref().map(|a| a.points)), (Some(1.0), Some("explorer"), Some(10.5)));
        let Step::Done(half) = step(share(&api), Some(0.5)) else { panic!("half") };
        assert_eq!((half.earned, half.reached.is_none(), half.nothing), (Some(0.5), true, None));
        let Step::Done(full) = step(share(&api), Some(0.0)) else { panic!("full") };
        assert_eq!((full.earned, full.nothing, full.after.as_ref().map(|a| a.points)), (Some(0.0), Some(Nothing::WorldHasThree), Some(-1.0)));
        let Step::Done(unread) = step(share(&api), Some(1.0)) else { panic!("unread") };
        assert_eq!((unread.earned, unread.after.is_none(), unread.nothing), (None, true, None));
        assert_eq!(step(share(&api), Some(1.0)), Step::Failed("Sign in to Orbiters in Settings first.".into()));
        assert!(matches!(step(share(&api), Some(1.0)), Step::Failed(_)), "an empty answer is no success");
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            assert_eq!(result_words(&first), "Shared publicly · +1 Explorer point · New title: Explorer");
            assert_eq!(result_words(&half), "Shared publicly · +0.5 Explorer points · 12.5 points · 37.5 to Navigator");
            assert_eq!(result_words(&full), "Shared publicly · No points: this world already has three public 3D pictures · -1 points · 11 to Explorer");
            assert_eq!(result_words(&unread), "Shared publicly");
        });
        assert_eq!(why_nothing(Some(1.0), false), Nothing::Unknown, "nothing earned without a known reason: said plainly");
        assert_eq!(why_nothing(Some(1.0), true), Nothing::SharedBefore);
    }

    /// The daily limit is said plainly at once; "not ready" is asked again once by itself, then said; other failures
    /// are as answered. The refusals are recognised from the errors the share returns.
    #[test]
    fn refusals_are_said_their_own_way_and_not_ready_is_retried_once() {
        use crate::controller::shares::{refusal, Refusal};
        assert_eq!(after_refusal(Some(Refusal::DailyLimit), false), AfterRefusal::Limited);
        assert_eq!(after_refusal(Some(Refusal::NotReady), false), AfterRefusal::RetryOnce);
        assert_eq!(after_refusal(Some(Refusal::NotReady), true), AfterRefusal::NotReady);
        assert_eq!(after_refusal(None, false), AfterRefusal::AsAnswered);
        let limit: anyhow::Error = orbiters_core::shares::ExplorerDailyLimit("x".into()).into();
        let not_ready: anyhow::Error = orbiters_core::account::ApiError { status: 503, message: "x".into(), code: None }.into();
        let forbidden: anyhow::Error = orbiters_core::account::ApiError { status: 403, message: "x".into(), code: None }.into();
        let rate: anyhow::Error = orbiters_core::shares::RateLimited { retry_after_s: 60, message: "x".into() }.into();
        assert_eq!([&limit, &not_ready, &forbidden, &rate].map(|e| refusal(e)), [Some(Refusal::DailyLimit), Some(Refusal::NotReady), None, None]);
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                for words in [LIMIT_TITLE, LIMIT_WHY, NOT_READY] {
                    assert_ne!(tr(words), words, "{language:?}");
                }
            });
        }
    }

    #[test]
    fn a_picture_s_identity_is_its_folder_s_name() {
        let elsewhere = if cfg!(windows) { r"D:\elsewhere\2026-11-19_10-00-00" } else { "/elsewhere/2026-11-19_10-00-00" };
        assert_eq!(offer_id("C:/Sessions/2026-11-19_10-00-00"), offer_id(elsewhere));
        assert_ne!(offer_id("C:/Sessions/2026-11-19_10-00-00"), offer_id("C:/Sessions/2026-11-19_10-00-01"));
    }

    #[test]
    fn titles_and_points_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                for key in ["explorer", "navigator", "discoverer", "multiverseTraveler"] {
                    let t = Title { key: key.into(), points: 0.0, name: "server".into() };
                    assert!(title_name(&t) != "server" && !title_name(&t).is_empty());
                }
                assert_eq!(title_name(&Title { key: "marcoPolo".into(), points: 0.0, name: String::new() }), "Marco polo", "kept as Enzo wrote it");
                assert_eq!(title_name(&Title { key: "newOne".into(), points: 0.0, name: "From the server".into() }), "From the server");
                for words in [NOTICE_TITLE, TAKE, EARNED_ONE, NONE_WORLD_FULL, EXPLORER_POINTS, NOTICES_SWITCH] {
                    assert_ne!(tr(words), words, "{language:?}");
                }
            });
        }
    }

    fn here(key: &str, taken: u64, shareable: bool, public: bool) -> HereCapture {
        HereCapture { key: key.into(), world_name: "Sample world".into(), taken, shareable, public }
    }

    /// REQUEST18 3: "Share 3D capture" is offered where this computer has a capture of the world and none of its captures
    /// is public: not without one, not once one is public; the newest that can be shared is the one offered.
    #[test]
    fn share_3d_capture_wants_a_capture_here_and_none_shared_publicly() {
        // No capture of this world here: nothing.
        assert_eq!(share_here("wrld_a", &[], false), None);
        // Captures, none public: the newest that can be shared (one cut short, with nothing to make a view from, is passed by).
        let some = [here("S/old", 10, true, false), here("S/new", 30, true, false), here("S/cut", 40, false, false)];
        let offered = share_here("wrld_a", &some, false).expect("offered");
        assert_eq!((offered.key.as_str(), offered.world_id.as_str(), offered.last.clone()), ("S/new", "wrld_a", None));
        // One of them public already: nothing, whichever it is.
        let one_public = [here("S/old", 10, true, true), here("S/new", 30, true, false)];
        assert_eq!(share_here("wrld_a", &one_public, false), None);
        // A public share confirmed in this run, before the records say it: nothing.
        assert_eq!(share_here("wrld_a", &some, true), None);
        // Only captures that cannot become a 3D view: nothing to share.
        assert_eq!(share_here("wrld_a", &[here("S/cut", 40, false, false)], false), None);
    }

    /// What the tile weighs is read from the sessions' manifests and this account's upload records: only this world's
    /// captures, public as the records say (by the folder, wherever the library was).
    #[test]
    fn captures_of_a_world_are_read_from_their_manifests_and_the_upload_records() {
        use orbiters_core::contracts::manifest::{SessionManifest, WorldInfo, MANIFEST_FILE};
        let root = std::env::temp_dir().join(format!("orbiters-share-here-{}", uuid::Uuid::new_v4().simple()));
        let session = |name: &str, world: &str, created: &str, depth: u64, keyframes: bool| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            if keyframes {
                std::fs::create_dir_all(dir.join("keyframes")).unwrap();
            }
            let mut m = SessionManifest { format: "orbiters.session".into(), created_utc: created.into(), ..Default::default() };
            m.world = Some(WorldInfo { id: Some(world.into()), name: Some("Sample world".into()), ..Default::default() });
            m.stats.frames = 100;
            m.stats.keyframes = 10;
            m.stats.depth_frames = depth;
            std::fs::write(dir.join(MANIFEST_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
            dir
        };
        let a = session("2026-11-20_10-00-00", "wrld_a", "2026-11-20T10:00:00Z", 100, true);
        let b = session("2026-11-20_11-00-00", "wrld_a", "2026-11-20T11:00:00Z", 100, true);
        session("2026-11-20_12-00-00", "wrld_b", "2026-11-20T12:00:00Z", 100, true);
        let no_depth = session("2026-11-20_13-00-00", "wrld_a", "2026-11-20T13:00:00Z", 0, true);
        let mut found = captures_of(&root, "wrld_a", &[]);
        found.sort_by_key(|c| c.taken);
        assert_eq!(found.iter().map(|c| (c.key.clone(), c.shareable, c.public)).collect::<Vec<_>>(), [
            (a.to_string_lossy().into_owned(), true, false),
            (b.to_string_lossy().into_owned(), true, false),
            (no_depth.to_string_lossy().into_owned(), false, false),
        ]);
        assert_eq!(share_here("wrld_a", &found, false).map(|h| h.key), Some(b.to_string_lossy().into_owned()));
        // Shared to friends only: still offered. Shared publicly (recorded where the library was before): not.
        let friends = Item { id: 5, public: false, ..Default::default() };
        assert!(share_here("wrld_a", &captures_of(&root, "wrld_a", &[(a.clone(), friends)]), false).is_some());
        let elsewhere = std::path::PathBuf::from("D:/Old library").join(a.file_name().unwrap());
        let public = Item { id: 6, public: true, ..Default::default() };
        assert_eq!(share_here("wrld_a", &captures_of(&root, "wrld_a", &[(elsewhere, public)]), false), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
