//! One game in the headset: the way its trackers go into it, chosen once when it starts, and where the headset and the hands come from.
//! Both lie in the memory N4N0 shares with the engine (`orbiters_trackers::memory`), under the name N4N0's overlay in the headset uses too:
//! whichever of the two is there first makes it.

use orbiters_core::app_log::Word;
use orbiters_core::locks::*;
use orbiters_core::log_info;
use orbiters_trackers::block::{Block, Received};
use orbiters_trackers::game::{self, Offers, Out, Way};
use orbiters_trackers::memory::Shared;
use orbiters_trackers::{osc, Pose, Quat, Tracker};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the engine names (`vr_features`): the memory of the overlay, and trackers in it.
const OVERLAY: &str = "overlay"; // i18n: not shown (a program's word)
const TRACKERS: &str = "trackers"; // i18n: not shown (a program's word)
/// The option of `steam play` for that memory.
pub(in crate::controller) const PANEL: &str = "--panel";
/// How often VRChat is told over OSC: more than it draws is of no use.
const OSC_EVERY: i64 = 10_000_000;
/// A start asked for and not to be seen as a game yet.
const TO_START: Duration = Duration::from_secs(60);

/// The person has Slime trackers here and all they need: a start in the headset gets a way for them.
static WANTED: AtomicBool = AtomicBool::new(false);
static DOOR: Mutex<Option<Door>> = Mutex::new(None);

struct Door {
    way: Way,
    // (Before the memory it lies in: it goes first.)
    block: Option<Block>,
    looks: Looks,
    memory: Shared,
    /// Made by us: ours to end.
    made: bool,
    since: Instant,
    osc_next: i64,
    head: Option<Quat>,
}

/// The headset's own poses, or those a game would be given, from an engine that does not leave the first.
enum Looks {
    Received(Received),
    Samples,
}

pub(super) fn want(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
}

/// The memory's name, one for each of N4N0's own folders: a second N4N0 over another folder has another. (The overlay's rule too.)
fn name() -> String {
    use sha2::Digest as _;
    let of = sha2::Sha256::digest(orbiters_core::paths::local_data_root().as_os_str().as_encoded_bytes());
    format!("/n4n0-{}", of[..8].iter().map(|b| format!("{b:02x}")).collect::<String>()) // i18n: not shown (a name in memory)
}

/// A start in the headset by an engine that does `features`: what its `--panel` takes, where the person has trackers.
pub(in crate::controller) fn start(features: &[String]) -> Option<String> {
    let has = |feature: &str| features.iter().any(|f| f == feature);
    if !WANTED.load(Ordering::Relaxed) || !(has(OVERLAY) || has(TRACKERS)) {
        return None;
    }
    let way = game::choose(None, Offers { engine: has(TRACKERS), osc: true })?;
    let name = name();
    let mut door = DOOR.locked();
    *door = None;
    match open(&name, way) {
        Ok(made) => {
            log_info!("trackers: a game in the headset gets them {way}", way = Word(match way { Way::OpenVr => "as SteamVR's", Way::Osc => "over OSC" })); // i18n: not shown (the log)
            *door = Some(made);
            Some(format!("shm:{name}")) // i18n: not shown (a program's option)
        }
        Err(e) => {
            orbiters_core::log_warn!("trackers: the memory shared with the engine could not be made: {e}", e = e); // i18n: not shown (the log)
            None
        }
    }
}

/// The memory with our block in it: the one that is there, or a new one.
fn open(name: &str, way: Way) -> std::io::Result<Door> {
    let (mut block, mut made) = (None, false);
    let memory = match Shared::open(name) {
        Ok(there) => there,
        // (One that is there and is none the engine knows: an older N4N0's.)
        Err(_) => {
            Shared::unlink(name);
            made = true;
            Shared::make(name, |new| {
                if way == Way::OpenVr {
                    // SAFETY: `Door` keeps the memory for as long as the block; nobody else in this process writes there.
                    block = Some(unsafe { Block::over(new.start()) });
                }
            })?
        }
    };
    if way == Way::OpenVr && block.is_none() {
        // SAFETY: as above. (The engine looks for the block when it starts, which is after this.)
        block = Some(unsafe { Block::again(memory.start()).unwrap_or_else(|| Block::over(memory.start())) });
    }
    // SAFETY: as above.
    let looks = if way == Way::OpenVr { Looks::Received(unsafe { Received::over(memory.start()) }) } else { Looks::Samples };
    Ok(Door { way, block, looks, memory, made, since: Instant::now(), osc_next: 0, head: None })
}

/// N4N0 began while a game was in the headset: it goes on in the memory that game has, if it has trackers there.
pub(super) fn find_again() {
    let mut door = DOOR.locked();
    if door.is_some() {
        return;
    }
    let Ok(memory) = Shared::open(&name()) else { return };
    // SAFETY: `Door` keeps the memory for as long as the block.
    let block = unsafe { Block::again(memory.start()) }.filter(Block::taken);
    // SAFETY: as above.
    let (way, looks) = if block.is_some() { (Way::OpenVr, Looks::Received(unsafe { Received::over(memory.start()) })) } else { (Way::Osc, Looks::Samples) };
    *door = Some(Door { way, block, looks, memory, made: false, since: Instant::now(), osc_next: 0, head: None });
}

/// Whether a game has a way for trackers now.
pub(super) fn there() -> bool {
    DOOR.locked().is_some()
}

/// The game is over, or never came (`starting`: none is to be seen yet, which is no news right after a start).
pub(super) fn over(starting: bool) {
    let mut door = DOOR.locked();
    if door.as_ref().is_some_and(|d| !starting || d.since.elapsed() > TO_START) {
        let made = door.take().is_some_and(|d| d.made);
        if made {
            Shared::unlink(&name());
        }
    }
}

/// The body now, on its way into the game. `send` takes one OSC bundle.
pub(super) fn give(points: &[Tracker], head: Option<&Pose>, now: i64, send: impl FnOnce(Vec<osc::Message>)) {
    let mut door = DOOR.locked();
    let Some(d) = door.as_mut() else { return };
    if d.way == Way::Osc && now < d.osc_next {
        return;
    }
    match game::out(d.way, points, head) {
        Out::Block(list) => drop(d.block.as_mut().map(|b| b.write(&list))),
        Out::Osc(messages) => {
            d.osc_next = now + OSC_EVERY;
            drop(door);
            if !messages.is_empty() {
                send(messages);
            }
        }
    }
}

/// After a full reset: VRChat's idea of ahead, over OSC alone.
pub(super) fn face() -> Option<osc::Message> {
    let door = DOOR.locked();
    door.as_ref().filter(|d| d.way == Way::Osc)?.head.map(osc::face)
}

/// The headset and the hands after number `seen`.
pub(super) fn look(seen: &mut u64) -> Option<(Option<Pose>, [Option<Pose>; 2])> {
    let mut door = DOOR.locked();
    let d = door.as_mut()?;
    let (number, head, hands) = match &d.looks {
        Looks::Received(received) => received.newest(*seen).map(|l| (l.number, l.head, l.hands))?,
        Looks::Samples => d.memory.sample(*seen).map(|(number, s)| (number, s.head, s.hands))?,
    };
    *seen = number;
    d.head = head.map(|h| h.turn).or(d.head);
    Some((head, hands))
}
