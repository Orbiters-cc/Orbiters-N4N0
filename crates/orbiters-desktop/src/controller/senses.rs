//! What the Automation page's flows can feel, measured by the tray service (batch 1239; the judging: `orbiters_n4n0_core::senses`).
//!
//! Where nothing runs: with no flow that is on wanting any of it there is no thread, no echo, no capture and nothing kept; a publish compares
//! three words. VRChat's frames are counted by whoever is beside it already (the overlay from what SteamVR records, the desktop panels' process from
//! what Windows counts of its program) and sent a second at a time ([`Controller::pace`]).
//!
//! The ping: one echo every second or two to [`HOST`], as Windows' own `ping` sends, on a thread that is there only while VRChat runs and a flow
//! wants it. Why not VRChat's own number: `orbiters_n4n0_core::senses`.

use super::{Controller, Shared};
use crate::senses_view::{Learn, Now};
use crate::state::Snapshot;
use orbiters_core::locks::*;
use orbiters_core::osc::OscValue;
use orbiters_n4n0_core::senses::poses::{self, Learner, Shown};
use orbiters_n4n0_core::senses::{Feel, Felt, Second, Senses};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const TASK: &str = "senses"; // i18n: not shown (a task's name)
/// VRChat's own name for its servers: what answers is their nearest address.
const HOST: &str = "api.vrchat.cloud"; // i18n: not shown (an address)
/// An echo that took longer never came.
const LONGEST: Duration = Duration::from_millis(2_000);
/// How long an address is kept, and how many unanswered echoes ask for it again.
const ADDRESS_KEPT: Duration = Duration::from_secs(10 * 60);
const MISSED_MOST: u32 = 5;
/// A look of the page measures for this long after it.
const LOOK: Duration = Duration::from_secs(4);
/// While a pose is shown to N4N0, whether it was taken is looked at this often.
const LEARN_LOOK: Duration = Duration::from_millis(500);
/// What was said just before the person muted is told this long after, once it is recognised.
const STILL_HEARD: Duration = Duration::from_secs(3);
/// A connection lost longer ago (Unix seconds in VRChat's log) is no news.
const NEWS_S: i64 = 60;

/// Sends one echo: how long it took (ms), none: no answer.
type Echo = std::sync::Arc<dyn Fn() -> Option<u32> + Send + Sync>;

#[derive(Default)]
pub(super) struct Runtime {
    senses: Senses,
    /// What the flows want.
    wanted: Vec<Feel>,
    /// Until when the page shows what is measured now.
    look: Option<Instant>,
    /// The thread that sends echoes runs.
    echoing: bool,
    /// VRChat runs here, and the person is muted in it.
    running: bool,
    muted: bool,
    /// Windows does not let VRChat's frames be counted on the desktop, as it last said.
    uncounted: bool,
    /// When they were last heard unmuted.
    unmuted: Option<Instant>,
    /// A pose is being shown to N4N0.
    learner: Option<Learner>,
    /// How that went, for the page.
    learn: Option<Learn>,
    /// The last lost connection known, told or not.
    dropped: Option<u64>,
    #[cfg(test)]
    told: Vec<Felt>,
    /// A test's echo; none in a test: nothing is sent.
    pub(super) echo: Option<Echo>,
}

/// Milliseconds on a clock that only goes forward.
fn now_ms() -> i64 {
    (orbiters_core::clock::now_ns() / 1_000_000) as i64
}

fn running(s: &Snapshot) -> bool {
    s.vrchat.running && !s.vrchat.remote
}

/// VRChat's frames say nothing of how it runs: a world loads, the headset lies on the desk, or VRChat is closed.
fn aside(s: &Snapshot) -> bool {
    let in_vr = s.steamvr.running && !s.n4n0.desktop_mode;
    !running(s) || !s.vrchat.world.arrived || (in_vr && s.steamvr.headset_in_use == Some(false))
}

impl Runtime {
    /// The page looks: both are measured, whatever the flows want.
    fn follow(&mut self) -> bool {
        let looking = self.look.is_some_and(|t| Instant::now() < t);
        let look = [Feel::LOW, Feel::SLOW].into_iter().filter(|_| looking);
        self.senses.want(self.wanted.iter().cloned().chain(look).collect::<Vec<_>>());
        looking
    }
}

impl Controller {
    pub(super) fn start_senses(self: &Shared) {
        use super::scheduler::{Lane, Step};
        self.schedule_with(Lane::Io, TASK, |s| (aside(s), running(s), s.vrchat.world.dropped_at), false, |ctl| {
            if ctl.quitting.load(Ordering::Relaxed) {
                return Step::Done;
            }
            Step::Wait(ctl.senses_turn())
        });
    }

    /// What the flows that are on wait for and check, all of it, each time that changes. Nothing: all of it stops.
    pub(super) fn senses_want(&self, feels: Vec<Feel>) {
        let mut rt = self.senses.locked();
        if rt.wanted == feels {
            return;
        }
        rt.wanted = feels;
        rt.follow();
        let felt = self.senses_poses(&mut rt);
        drop(rt);
        self.felt(felt);
        self.senses_ears();
        self.scheduler.wake(TASK);
    }

    /// Whether `feel`, one of those wanted, is so now; none: not known.
    pub(super) fn senses_now(&self, feel: &Feel) -> Option<bool> {
        self.senses.locked().senses.now(now_ms(), feel)
    }

    pub(crate) fn senses_ask(&self, ask: crate::senses_view::Ask) {
        match ask {
            crate::senses_view::Ask::Look => self.senses_look(),
            crate::senses_view::Ask::Learn { on } => self.senses_learn(on),
        }
    }

    /// The page shows what is measured now (asked every second or so): `state.senses.now` until a moment after the last time.
    fn senses_look(&self) {
        let first = self.senses.locked().look.replace(Instant::now() + LOOK).is_none();
        if first {
            self.scheduler.wake(TASK);
        }
    }

    /// The phrases to listen for, as the flows, VRChat and its microphone are now: N4N0's ears open the microphone for them, or let it go.
    fn senses_ears(&self) {
        let (phrases, resting) = {
            let mut rt = self.senses.locked();
            let muted = self.n4n0.muted();
            if muted && !rt.muted {
                rt.unmuted = Some(Instant::now());
            }
            if std::mem::replace(&mut rt.muted, muted) != muted {
                self.scheduler.wake(TASK);
            }
            let phrases = rt.senses.phrases(rt.running, rt.muted);
            let resting = phrases.is_empty() && !rt.senses.phrases(rt.running, false).is_empty();
            (phrases, resting)
        };
        // A computer whose sound N4N0 does not read hears none.
        let hears = orbiters_core::here::HERE.sound;
        self.n4n0.listen_for(if hears { phrases } else { Vec::new() }, hears && resting);
    }

    /// N4N0's ears heard these phrases in one breath.
    pub(super) fn senses_heard(&self, said: &[String]) {
        let rt = self.senses.locked();
        let muted = rt.muted && rt.unmuted.is_none_or(|at| at.elapsed() > STILL_HEARD);
        let felt = rt.senses.heard(said, rt.running, muted);
        drop(rt);
        self.felt(felt);
    }

    /// The avatar's parameters are heard from now on, if a flow wants a pose, or not at all; and what it said until now is known.
    fn senses_poses(&self, rt: &mut Runtime) -> Vec<Felt> {
        let wanted = rt.senses.needs().pose;
        let heard = self.senses_hear.swap(wanted || rt.learner.is_some(), Ordering::Relaxed);
        if !wanted {
            return Vec::new();
        }
        let mut felt = Vec::new();
        for (name, to) in self.parameters_said() {
            if rt.senses.listens_to(&name) {
                felt.extend(rt.senses.said(now_ms(), &name, to));
            }
        }
        if !heard {
            felt.extend(rt.senses.stance(now_ms(), self.n4n0.stance()));
        }
        felt
    }

    /// The avatar's parameters as it last said them (thousandths).
    fn parameters_said(&self) -> Vec<(String, i64)> {
        let osc = self.osc_values.locked();
        let names: Vec<String> = osc.latest.keys().filter(|n| n.starts_with(super::PARAMETERS_PREFIX)).cloned().collect();
        let said = |n: String| {
            let to = super::flows::thousandths(osc.latest.get(&n)?.0.first()?)?;
            Some((n[super::PARAMETERS_PREFIX.len()..].to_string(), to))
        };
        names.into_iter().filter_map(said).collect()
    }

    /// The avatar said `name` is `value` (the thread that listens to VRChat, after N4N0 heard it): nothing unless a flow wants a pose.
    pub(super) fn senses_parameter(&self, name: &str, value: &OscValue) {
        if name == "MuteSelf" { // i18n: not shown (VRChat's parameter)
            self.senses_ears();
        }
        if !self.senses_hear.load(Ordering::Relaxed) || super::osc_ctl::face_tracking(name) {
            return;
        }
        let bears = poses::bears(name);
        let mut rt = self.senses.locked();
        let listens = rt.senses.listens_to(name);
        if !bears && !listens && rt.learner.is_none() {
            return;
        }
        let Some(to) = super::flows::thousandths(value) else { return };
        let (now, stance) = (now_ms(), bears.then(|| self.n4n0.stance()));
        if let Some(learner) = rt.learner.as_mut() {
            learner.said(now, name, to);
            if let Some(stance) = &stance {
                learner.stance(now, stance.clone());
            }
        }
        let mut felt = if listens { rt.senses.said(now, name, to) } else { Vec::new() };
        if let Some(stance) = stance {
            felt.extend(rt.senses.stance(now, stance));
        }
        let again = rt.senses.poses_due(now).1.is_some();
        drop(rt);
        if again {
            self.scheduler.wake(TASK);
        }
        self.felt(felt);
    }

    /// VRChat loads an avatar: what it says first is how it is.
    pub(super) fn senses_avatar_loads(&self) {
        if self.senses_hear.load(Ordering::Relaxed) {
            self.senses.locked().senses.avatar_loads(now_ms());
        }
    }

    /// "Learn this pose": from now on what the avatar says is looked at, until a pose came of it (`state.senses.learn`) or it is stopped.
    fn senses_learn(&self, on: bool) {
        let before = if on { self.parameters_said() } else { Vec::new() };
        let mut rt = self.senses.locked();
        rt.learner = on.then(|| Learner::new(now_ms(), self.n4n0.stance(), before));
        rt.learn = on.then_some(Learn::Waiting);
        self.senses_hear.store(on || rt.senses.needs().pose, Ordering::Relaxed);
        drop(rt);
        self.scheduler.wake(TASK);
    }

    /// One turn of the task: what is wanted told to who measures it, and the page's numbers while it looks.
    fn senses_turn(self: &Shared) -> Option<Duration> {
        self.senses_observe(&self.view());
        let (needs, now, echo, learn, again, felt, muted) = {
            let mut rt = self.senses.locked();
            let looking = rt.follow();
            if !looking {
                rt.look = None;
            }
            let needs = rt.senses.needs();
            let now = looking.then(|| {
                let (fps, ping) = rt.senses.shown(now_ms());
                Now { fps, ping, uncounted: rt.uncounted }
            });
            let echo = needs.echo_ms.is_some() && rt.running && !rt.echoing;
            rt.echoing |= echo;
            if let Some(shown) = rt.learner.as_ref().and_then(|l| l.done(now_ms())) {
                rt.learner = None;
                rt.learn = Some(match shown { Shown::Pose(held) => Learn::Pose { held }, Shown::Nothing => Learn::Nothing });
                self.senses_hear.store(needs.pose, Ordering::Relaxed);
            }
            // A pose N4N0 put the avatar into ends without a word of VRChat's: it is asked for as long as it is not known.
            let mut felt = Vec::new();
            if needs.pose && rt.running {
                let stance = self.n4n0.stance();
                felt = rt.senses.stance(now_ms(), stance);
            }
            let (more, next) = rt.senses.poses_due(now_ms());
            felt.extend(more);
            let learning = rt.learner.as_ref().map(|_| LEARN_LOOK);
            let again = [now.map(|_| Duration::from_secs(1)), next.map(|ms| Duration::from_millis(ms as u64)), learning].into_iter().flatten().min();
            // Whether they are muted is nobody's business but a phrase flow's.
            let muted = rt.muted && rt.wanted.iter().any(|f| matches!(f, Feel::Said { .. }));
            (needs, now, echo, rt.learn.clone(), again, felt, muted)
        };
        self.felt(felt);
        if echo {
            let ctl = self.clone();
            if std::thread::Builder::new().name("echo".into()).spawn(move || ctl.echoes()).is_err() {
                self.senses.locked().echoing = false;
            }
        }
        self.update_if(|s| {
            let is = crate::senses_view::Status { frames: needs.frames, now, muted, learn: learn.clone() };
            let changed = s.senses != is;
            if changed {
                s.senses = is;
            }
            changed
        });
        again
    }

    /// Whether VRChat's frames count now, and whether its log says that it lost its connection.
    fn senses_observe(&self, s: &Snapshot) {
        let mut rt = self.senses.locked();
        rt.senses.aside(now_ms(), aside(s));
        rt.running = running(s);
        rt.uncounted &= rt.running;
        let lost = s.vrchat.world.dropped_at;
        let news = lost != rt.dropped && lost.is_some_and(|at| super::flows::now_s() - at as i64 <= NEWS_S);
        rt.dropped = lost;
        let felt = if news { rt.senses.dropped() } else { Vec::new() };
        drop(rt);
        self.felt(felt);
        self.senses_ears();
    }

    /// VRChat's last second of frames, from the overlay or the desktop panels' process; none: Windows does not let them be counted.
    pub(crate) fn pace(&self, second: Option<Second>) {
        let felt = {
            let mut rt = self.senses.locked();
            rt.uncounted = second.is_none();
            second.map(|s| rt.senses.second(now_ms(), s)).unwrap_or_default()
        };
        self.felt(felt);
    }

    fn felt(&self, felt: Vec<Felt>) {
        felt.into_iter().for_each(|f| self.flows_felt(f));
    }

    /// The flows that start by it start. Whoever runs the flows puts this where they are.
    fn flows_felt(&self, felt: Felt) {
        #[cfg(test)]
        self.senses.locked().told.push(felt);
        #[cfg(not(test))]
        let _ = felt;
    }

    // ---- The connection ---------------------------------------------------------------------------------------------------------------

    /// The echoes, one after the other, until no flow wants them or VRChat closed.
    fn echoes(self: Shared) {
        let mut line = Line::default();
        loop {
            let began = Instant::now();
            let (every, echo) = {
                let mut rt = self.senses.locked();
                let every = rt.senses.needs().echo_ms.filter(|_| rt.running && !self.quitting.load(Ordering::Relaxed));
                let Some(every) = every else {
                    rt.senses.echo_stopped();
                    rt.echoing = false;
                    return;
                };
                (every, rt.echo.clone())
            };
            let took = match echo {
                Some(echo) => echo(),
                None => line.echo(),
            };
            let felt = self.senses.locked().senses.echo(now_ms(), took);
            self.felt(felt);
            std::thread::sleep(Duration::from_millis(u64::from(every)).saturating_sub(began.elapsed()));
        }
    }
}

/// The address echoes go to.
#[derive(Default)]
struct Line {
    to: Option<(IpAddr, Instant)>,
    missed: u32,
}

impl Line {
    fn echo(&mut self) -> Option<u32> {
        if cfg!(test) {
            return None;
        }
        if self.to.is_none_or(|(_, since)| since.elapsed() > ADDRESS_KEPT) || self.missed >= MISSED_MOST {
            self.missed = 0;
            if let Some(found) = address(HOST) {
                self.to = Some((found, Instant::now()));
            }
        }
        let took = echo_to(self.to?.0, LONGEST);
        self.missed = if took.is_some() { 0 } else { self.missed + 1 };
        took
    }
}

/// An address of `host`, the older kind first: Windows sends it an echo.
fn address(host: &str) -> Option<IpAddr> {
    let all: Vec<IpAddr> = (host, 443).to_socket_addrs().ok()?.map(|a| a.ip()).collect();
    all.iter().find(|a| a.is_ipv4()).or(all.first()).copied()
}

/// How long it takes `to` to answer (ms).
fn echo_to(to: IpAddr, longest: Duration) -> Option<u32> {
    #[cfg(windows)]
    if let IpAddr::V4(to) = to {
        return icmp::echo(to, longest);
    }
    // Where a program may not send an echo: a connection's first answer comes after as long, and it is closed at once.
    let began = Instant::now();
    std::net::TcpStream::connect_timeout(&SocketAddr::new(to, 443), longest).ok()?;
    Some(began.elapsed().as_millis() as u32)
}

/// Windows' own echo, as its `ping` sends it: no socket, no administrator, and nothing that listens.
#[cfg(windows)]
mod icmp {
    use std::ffi::c_void;
    use std::net::Ipv4Addr;
    use std::time::Duration;

    #[link(name = "iphlpapi")]
    extern "system" {
        fn IcmpCreateFile() -> isize;
        fn IcmpCloseHandle(handle: isize) -> i32;
        #[allow(clippy::too_many_arguments)]
        fn IcmpSendEcho(handle: isize, to: u32, data: *const c_void, size: u16, options: *const c_void, reply: *mut c_void, reply_size: u32, timeout_ms: u32) -> u32;
    }

    /// `ICMP_ECHO_REPLY` (ipexport.h).
    #[repr(C)]
    struct Reply {
        address: u32,
        status: u32,
        round_trip_ms: u32,
        data_size: u16,
        reserved: u16,
        data: *const c_void,
        options: [u8; 4],
        options_data: *const c_void,
    }

    pub(super) fn echo(to: Ipv4Addr, longest: Duration) -> Option<u32> {
        const DATA: [u8; 32] = [0; 32];
        // Room for the reply, its data and the eight bytes an error takes; in words, for the reply's alignment.
        let mut room = [0u64; 16];
        // SAFETY: the handle is this call's own and closed below; the data and the room for the reply outlive the call, their sizes are
        // theirs, and the reply is read only when one came.
        unsafe {
            let handle = IcmpCreateFile();
            if handle == -1 {
                return None;
            }
            let came = IcmpSendEcho(handle, u32::from_ne_bytes(to.octets()), DATA.as_ptr().cast(), DATA.len() as u16, std::ptr::null(), room.as_mut_ptr().cast(), std::mem::size_of_val(&room) as u32, longest.as_millis() as u32);
            IcmpCloseHandle(handle);
            let reply = &*room.as_ptr().cast::<Reply>();
            (came > 0 && reply.status == 0).then_some(reply.round_trip_ms)
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn this_computer_answers_itself_and_an_address_nobody_has_does_not() {
            assert!(super::echo([127, 0, 0, 1].into(), std::time::Duration::from_millis(500)).is_some_and(|ms| ms < 200));
            assert_eq!(super::echo([0, 0, 0, 0].into(), std::time::Duration::from_millis(100)), None);
        }
    }
}

#[cfg(test)]
#[path = "senses_tests.rs"]
mod tests;
