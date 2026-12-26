//! The VRChats running on this computer (the roster), and which one the app follows: its **target**. Several run at once when
//! a person plays on two accounts, or when a VRChat was started beside theirs on a profile of its own (`--profile=N` with
//! OSC ports of its own, `orbiters_core::vrchat_head`).
//!
//! - The app follows one VRChat: its process, its log, its OSC. The person's own by default, or the one they choose on the
//!   Capture page. The others are known and left alone: their logs are skipped, their datagrams dropped.
//! - A VRChat the app did not start for the person has a **mark** ([`SideMark`]): its profile, ports, process and log. It is
//!   never taken for the person's, with or without its process known yet.
//! - For one recording the app may be **lent** to a marked VRChat ([`Sides::lend`]), one at a time, and is given back.

use orbiters_core::locks::*;
use orbiters_booster::vrchat::BornNs;
use orbiters_core::vrchat_head::{complete_args, osc_arg, read_head, VRCHAT_OSC_IN};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A VRChat beside the person's, as the app needs to know it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideMark {
    pub session: String,
    pub profile: u32,
    pub osc_in: u16,
    pub osc_out: u16,
    pub pid: Option<u32>,
    pub log: Option<PathBuf>,
    /// Its VRChat's OSCQuery service (`Advertising Service VRChat-Client-… of type OSCQuery on <port>`).
    pub query: Option<SocketAddr>,
}

/// Who drives a VRChat running on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Driver {
    /// The person's own: started by them (Steam, VRChat's launcher, a link), without a mark.
    Person,
    /// An agent's, on the default profile and VRChat's default ports: only while the person runs no VRChat of their own.
    Main,
    /// An agent's, marked, by its session's id.
    Session(String),
    /// Started beside others (its `--profile` of 1 or more with that profile's own `--osc`, marks no person's start has) but
    /// held by no session now: an earlier run of the app's, or one whose agent left it running. Never the person's
    /// (2026-11-15 13:48: such a VRChat of An agent's, PID 8244, was counted as the person's).
    Left,
}

/// One VRChat running on this computer, as the app knows it ([`Sides::set_roster`]).
#[derive(Clone, Debug, PartialEq)]
pub struct VrchatRun {
    pub pid: u32,
    /// When its process started (0 when Windows would not say).
    pub started_ns: BornNs,
    /// VRChat's `--profile` (0 without one).
    pub profile: u32,
    /// Whether `profile` is known: its log said its arguments, or its mark did.
    pub profile_known: bool,
    pub log: Option<PathBuf>,
    /// Where it takes OSC input: its `--osc` in port, or VRChat's default.
    pub osc_in: u16,
    /// Its OSCQuery service (`Advertising Service VRChat-Client-… of type OSCQuery on <port>`).
    pub query: Option<SocketAddr>,
    /// The account signed in (id, display name).
    pub account: Option<(String, String)>,
    /// Whether that is who is signed in now, for certain (the last its log says, read to its end).
    pub account_sure: bool,
    /// Whether `log` is its own for certain: made at or after its start, and no other VRChat's.
    pub log_sure: bool,
    /// Its log says nobody is signed in now.
    pub signed_out: bool,
    /// Its command line names exactly one profile (or none: the default one).
    pub one_profile: bool,
    pub world: Option<String>,
    /// Where its log says it is, and what became of the places handed to it.
    pub travels: orbiters_core::vrchat_log::Travels,
    /// Desktop (`--no-vr`) or in VR; unknown until its log said.
    pub desktop: Option<bool>,
    /// Whether its camera is open, as its own OSCQuery tree says (a mark for the picker, never proof for a recording).
    pub camera: Option<bool>,
    pub driver: Driver,
}

/// The VRChat the app follows by default among `runs`: the person's own (the one on VRChat's default ports first, then
/// the one started last), else an agent's on the default profile. Never a marked one's or one left running.
pub fn default_target(runs: &[VrchatRun]) -> Option<&VrchatRun> {
    runs.iter()
        .filter(|r| r.driver == Driver::Person)
        .min_by_key(|r| (r.osc_in != VRCHAT_OSC_IN, std::cmp::Reverse(r.started_ns), r.pid))
        .or_else(|| runs.iter().find(|r| r.driver == Driver::Main))
}

/// Every VRChat running (the roster), the marked ones, and the one the app follows: for the app's watchers, its OSC and its
/// capture, whose target the person may choose.
#[derive(Default)]
pub struct Sides {
    inner: Mutex<SidesInner>,
}

#[derive(Default)]
struct SidesInner {
    marks: Vec<SideMark>,
    /// The session the app is lent to for a 3D picture.
    lent: Option<String>,
    /// A marked VRChat is being started: a log created meanwhile, whose arguments are not written yet, may be its own.
    launching: Option<Instant>,
    /// The agent's VRChat on the default profile (which the app follows when the person runs none).
    main: Option<u32>,
    /// Logs read for their arguments (only once they are all written).
    heads: HashMap<PathBuf, Vec<String>>,
    /// Every VRChat running, once the watcher looked (`None` before: the rules of before apply).
    roster: Option<Vec<VrchatRun>>,
    /// The VRChat the person chose to take pictures in, while it runs.
    chosen: Option<u32>,
    /// What a VRChat the app did not follow said of its camera over OSC (open, when), by process.
    camera_heard: HashMap<u32, (bool, u64)>,
}

/// How long a marked VRChat's new log, while it starts, may stay without its arguments before it counts as somebody else's.
const LAUNCH_GRACE: Duration = Duration::from_secs(20);

impl Sides {
    pub fn put(&self, mark: SideMark) {
        let mut inner = self.inner.locked();
        inner.marks.retain(|m| m.session != mark.session);
        inner.marks.push(mark);
    }

    pub fn remove(&self, session: &str) {
        let mut inner = self.inner.locked();
        inner.marks.retain(|m| m.session != session);
        if inner.lent.as_deref() == Some(session) {
            inner.lent = None;
        }
    }

    pub fn marks(&self) -> Vec<SideMark> {
        self.inner.locked().marks.clone()
    }

    pub fn launching(&self, on: bool) {
        self.inner.locked().launching = on.then(Instant::now);
    }

    pub fn set_main(&self, pid: Option<u32>) {
        self.inner.locked().main = pid;
    }

    pub fn main_pid(&self) -> Option<u32> {
        self.inner.locked().main
    }

    pub fn side_pids(&self) -> Vec<u32> {
        self.inner.locked().marks.iter().filter_map(|m| m.pid).collect()
    }

    /// Lends the app to `session` (`None`: gives it back). Refused when it is lent to another.
    pub fn lend(&self, session: Option<&str>) -> bool {
        let mut inner = self.inner.locked();
        match (session, inner.lent.as_deref()) {
            (Some(s), Some(l)) if s != l => false,
            _ => {
                inner.lent = session.map(str::to_string);
                true
            }
        }
    }

    pub fn lent(&self) -> Option<SideMark> {
        let inner = self.inner.locked();
        let lent = inner.lent.as_deref()?;
        inner.marks.iter().find(|m| m.session == lent).cloned()
    }

    /// The VRChat the app follows among `running`: the one it is lent to, else its target in the roster, else (before the
    /// roster is known) one that is not marked (the person's, or an agent's on the default profile), else none.
    pub fn app_pid(&self, running: &[u32]) -> Option<u32> {
        let sides = self.side_pids();
        if let Some(pid) = self.lent().and_then(|m| m.pid).filter(|p| running.contains(p)) {
            return Some(pid);
        }
        if self.inner.locked().roster.is_some() {
            return self.target().map(|t| t.pid).filter(|p| running.contains(p));
        }
        running.iter().copied().find(|p| !sides.contains(p))
    }

    /// Every VRChat running, as the watcher last saw them, with each one's driver brought up to date with the sessions.
    pub fn set_roster(&self, mut runs: Vec<VrchatRun>) {
        let mut inner = self.inner.locked();
        for run in &mut runs {
            if let Some(mark) = inner.marks.iter().find(|m| m.pid == Some(run.pid)) {
                run.driver = Driver::Session(mark.session.clone());
            } else if inner.main == Some(run.pid) {
                run.driver = Driver::Main;
            }
        }
        if inner.chosen.is_some_and(|c| !runs.iter().any(|r| r.pid == c)) {
            inner.chosen = None;
        }
        inner.camera_heard.retain(|pid, _| runs.iter().any(|r| r.pid == *pid));
        inner.roster = Some(runs);
    }

    /// Whether the watcher looked at the VRChats running yet.
    pub fn roster_known(&self) -> bool {
        self.inner.locked().roster.is_some()
    }

    pub fn roster(&self) -> Vec<VrchatRun> {
        self.inner.locked().roster.clone().unwrap_or_default()
    }

    /// The person chooses which VRChat their pictures are taken in (`None`: the default, their own).
    pub fn choose(&self, pid: Option<u32>) {
        let mut inner = self.inner.locked();
        inner.chosen = pid.filter(|p| inner.roster.as_ref().is_none_or(|r| r.iter().any(|x| x.pid == *p)));
    }

    pub fn chosen(&self) -> Option<u32> {
        self.inner.locked().chosen
    }

    /// The VRChat the person's capture follows: the one they chose, else [`default_target`]. A loan does not change it.
    pub fn person_target(&self) -> Option<VrchatRun> {
        let inner = self.inner.locked();
        let runs = inner.roster.as_ref()?;
        inner.chosen.and_then(|c| runs.iter().find(|r| r.pid == c)).or_else(|| default_target(runs)).cloned()
    }

    /// The VRChat the app follows now: the one it is lent to for a picture, else [`Sides::person_target`].
    pub fn target(&self) -> Option<VrchatRun> {
        let lent = self.lent();
        let inner = self.inner.locked();
        let runs = inner.roster.as_ref()?;
        if let Some(mark) = lent {
            let run = mark.pid.and_then(|p| runs.iter().find(|r| r.pid == p)).cloned();
            return run.or_else(|| {
                mark.pid.map(|pid| VrchatRun {
                    pid,
                    started_ns: BornNs::default(),
                    profile: mark.profile,
                    profile_known: true,
                    log: mark.log.clone(),
                    osc_in: mark.osc_in,
                    query: mark.query,
                    account: None,
                    account_sure: false,
                    log_sure: false,
                    signed_out: false,
                    one_profile: true,
                    world: None,
                    travels: Default::default(),
                    desktop: Some(true),
                    camera: None,
                    driver: Driver::Session(mark.session.clone()),
                })
            });
        }
        inner.chosen.and_then(|c| runs.iter().find(|r| r.pid == c)).or_else(|| default_target(runs)).cloned()
    }

    /// What a VRChat the app does not follow said of its camera over OSC, while it was not followed.
    pub fn camera_heard(&self, pid: u32) -> Option<(bool, u64)> {
        self.inner.locked().camera_heard.get(&pid).copied()
    }

    pub fn hear_camera(&self, pid: u32, open: bool, at_ns: u64) {
        self.inner.locked().camera_heard.insert(pid, (open, at_ns));
    }

    /// The processes of every VRChat known to run (the roster's and the sessions').
    pub fn known_pids(&self) -> Vec<u32> {
        let inner = self.inner.locked();
        let mut pids: Vec<u32> = inner.roster.iter().flatten().map(|r| r.pid).collect();
        pids.extend(inner.marks.iter().filter_map(|m| m.pid));
        pids.extend(inner.main);
        pids.sort_unstable();
        pids.dedup();
        pids
    }

    /// Whether the app leaves this log alone: a marked VRChat's that the app is not lent to. A log is one when its mark names
    /// it, or when its arguments name a mark's `--osc` ports; a log without its arguments yet, new while a marked VRChat
    /// starts, waits too (a person's VRChat starting in those seconds is followed a moment later).
    pub fn skips_log(&self, path: &Path) -> bool {
        // The roster names the target's log: that one, and no other (the VRChat followed and its log are one).
        if let Some(target) = self.target() {
            if let Some(log) = &target.log {
                return log != path;
            }
        }
        let mut inner = self.inner.locked();
        if inner.roster.iter().flatten().any(|r| r.log.as_deref() == Some(path)) {
            // A log of a VRChat the app does not follow.
            return true;
        }
        let lent_log = inner.lent.as_ref().and_then(|l| inner.marks.iter().find(|m| &m.session == l)).and_then(|m| m.log.clone());
        if lent_log.as_deref() == Some(path) {
            return false;
        }
        if inner.marks.iter().any(|m| m.log.as_deref() == Some(path)) {
            return true;
        }
        if inner.marks.is_empty() && inner.launching.is_none() {
            return false;
        }
        let args = match inner.heads.get(path) {
            Some(args) => args.clone(),
            None => {
                let head = read_head(path, 64 * 1024);
                match complete_args(&head) {
                    Some(args) => {
                        if inner.heads.len() > 64 {
                            inner.heads.clear();
                        }
                        inner.heads.insert(path.to_path_buf(), args.clone());
                        args
                    }
                    // Not written yet: a marked VRChat's, while one starts.
                    None => return inner.launching.is_some_and(|at| at.elapsed() < LAUNCH_GRACE),
                }
            }
        };
        let lent = inner.lent.clone();
        inner.marks.iter().any(|m| Some(&m.session) != lent.as_ref() && args.iter().any(|a| *a == osc_arg(m.osc_in, m.osc_out)))
    }
}

/// The app's OSC filter: a datagram whose source port belongs to a marked VRChat is dropped (unless the app is lent to
/// it). Measured 2026-11-15: a VRChat on a profile of its own finds the app's OSC service over mDNS like any VRChat and sends its
/// avatar's values there too, from a UDP socket of its own process (profile 1 sent ~330 a second from port 57303, which
/// Windows' UDP table lists under its process id).
///
/// With several VRChats (the roster), only the one the app follows is heard: a datagram of any other VRChat is dropped,
/// and what it says of its camera kept for it ([`Sides::camera_heard`]), so that choosing it later knows whether its camera
/// is open without waiting for it to say so again.
pub fn datagram_filter(sides: std::sync::Arc<Sides>) -> orbiters_core::osc::DatagramFilter {
    let owners: Mutex<(HashMap<u16, u32>, Option<Instant>)> = Mutex::new((HashMap::new(), None));
    std::sync::Arc::new(move |from: SocketAddr, datagram: &[u8]| {
        let known = sides.known_pids();
        if known.len() < 2 && sides.side_pids().is_empty() {
            return true;
        }
        let owner = {
            let mut owners = owners.locked();
            if !owners.0.contains_key(&from.port()) && owners.1.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                *owners = (udp_owners(), Some(Instant::now()));
            }
            owners.0.get(&from.port()).copied()
        };
        let followed = sides.target().map(|t| t.pid).or_else(|| sides.lent().and_then(|m| m.pid));
        takes_datagram(&sides, owner, followed, datagram)
    })
}

/// [`datagram_filter`]'s rule, given the datagram's owning process and the VRChat followed.
pub fn takes_datagram(sides: &Sides, owner: Option<u32>, followed: Option<u32>, datagram: &[u8]) -> bool {
    let Some(pid) = owner else { return true };
    if Some(pid) == followed {
        return true;
    }
    let side = sides.side_pids().contains(&pid);
    if !side && !sides.known_pids().contains(&pid) {
        // Not a VRChat (another OSC program), or one not seen yet: as before.
        return true;
    }
    if let Some(open) = camera_mode_in(datagram) {
        sides.hear_camera(pid, open, orbiters_core::clock::now_ns());
    }
    false
}

/// Whether a datagram says VRChat's camera is open (`/usercamera/Mode` not 0), when it says.
pub fn camera_mode_in(datagram: &[u8]) -> Option<bool> {
    const MODE: &[u8] = b"/usercamera/Mode";
    if !datagram.windows(MODE.len()).any(|w| w == MODE) {
        return None;
    }
    fn find(packet: rosc::OscPacket) -> Option<bool> {
        match packet {
            rosc::OscPacket::Message(m) if m.addr == "/usercamera/Mode" => match m.args.first() {
                Some(rosc::OscType::Int(mode)) => Some(*mode != 0),
                _ => None,
            },
            rosc::OscPacket::Message(_) => None,
            rosc::OscPacket::Bundle(b) => b.content.into_iter().filter_map(find).next_back(),
        }
    }
    rosc::decoder::decode_udp(datagram).ok().and_then(|(_, p)| find(p))
}

/// Which process owns each IPv4 UDP port on this computer (`GetExtendedUdpTable`, what `netstat -ano` reads), or with `tcp` each TCP one
/// that is listened on: a plain query of the system's table, nothing opened in any process.
#[cfg(windows)]
fn port_table(tcp: bool, family: u32) -> Vec<u32> {
    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetExtendedUdpTable(table: *mut core::ffi::c_void, size: *mut u32, order: i32, family: u32, class: i32, reserved: u32) -> u32;
        fn GetExtendedTcpTable(table: *mut core::ffi::c_void, size: *mut u32, order: i32, family: u32, class: i32, reserved: u32) -> u32;
    }
    const UDP_TABLE_OWNER_PID: i32 = 1;
    const TCP_TABLE_OWNER_PID_LISTENER: i32 = 3;
    type Read = unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32, i32, u32, i32, u32) -> u32;
    let (read, class) = if tcp { (GetExtendedTcpTable as Read, TCP_TABLE_OWNER_PID_LISTENER) } else { (GetExtendedUdpTable as Read, UDP_TABLE_OWNER_PID) };
    let mut size = 0u32;
    // SAFETY: a size query with no buffer, then a call into a buffer of the size asked for, read within its length.
    unsafe {
        read(std::ptr::null_mut(), &mut size, 0, family, class, 0);
        for _ in 0..3 {
            let mut buffer = vec![0u32; (size as usize).div_ceil(4) + 64];
            let mut have = (buffer.len() * 4) as u32;
            let status = read(buffer.as_mut_ptr().cast(), &mut have, 0, family, class, 0);
            if status == 122 {
                // ERROR_INSUFFICIENT_BUFFER: sockets came meanwhile.
                size = have;
                continue;
            }
            if status != 0 {
                break;
            }
            return buffer;
        }
    }
    vec![0]
}

/// A process that holds a port, and where (IPv4; what listens on every address of IPv6 is said as every address: it may hear
/// IPv4 too).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UdpHeld {
    pub at: std::net::Ipv4Addr,
    pub port: u16,
    pub pid: u32,
}

/// Every UDP port held on this computer.
#[cfg(windows)]
pub(crate) fn udp_held() -> Vec<UdpHeld> {
    let port = |raw: u32| u16::from_be((raw & 0xFFFF) as u16);
    // MIB_UDPTABLE_OWNER_PID: a count, then rows of (address, port in network order, process id).
    let four = port_table(false, 2);
    let count = (four[0] as usize).min((four.len() - 1) / 3);
    let mut held: Vec<UdpHeld> = four[1..1 + count * 3].as_chunks::<3>().0.iter().map(|r| UdpHeld { at: std::net::Ipv4Addr::from(r[0].to_ne_bytes()), port: port(r[1]), pid: r[2] }).collect();
    // MIB_UDP6TABLE_OWNER_PID: the same with an address of four, and its scope.
    let six = port_table(false, 23);
    let count = (six[0] as usize).min((six.len() - 1) / 7);
    held.extend(six[1..1 + count * 7].as_chunks::<7>().0.iter().filter(|r| r[..4] == [0; 4]).map(|r| UdpHeld { at: std::net::Ipv4Addr::UNSPECIFIED, port: port(r[5]), pid: r[6] })); // network: not a socket (one another program holds)
    held
}

#[cfg(target_os = "macos")]
pub(crate) fn udp_held() -> Vec<UdpHeld> {
    orbiters_core::mac_ports::udp().into_iter().map(|h| UdpHeld { at: h.at, port: h.port, pid: h.pid }).collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn udp_held() -> Vec<UdpHeld> {
    Vec::new()
}

/// Every TCP port listened on, by whom and where.
#[cfg(windows)]
pub(crate) fn tcp_held() -> Vec<UdpHeld> {
    let port = |raw: u32| u16::from_be((raw & 0xFFFF) as u16);
    // MIB_TCPTABLE_OWNER_PID: a count, then rows of (state, address, port, the other's address and port, process id).
    let four = port_table(true, 2);
    let count = (four[0] as usize).min((four.len() - 1) / 6);
    let mut held: Vec<UdpHeld> = four[1..1 + count * 6].as_chunks::<6>().0.iter().map(|r| UdpHeld { at: std::net::Ipv4Addr::from(r[1].to_ne_bytes()), port: port(r[2]), pid: r[5] }).collect();
    // MIB_TCP6TABLE_OWNER_PID: an address of four, its scope and port, the other's, the state, the process id.
    let six = port_table(true, 23);
    let count = (six[0] as usize).min((six.len() - 1) / 14);
    held.extend(six[1..1 + count * 14].as_chunks::<14>().0.iter().filter(|r| r[..4] == [0; 4]).map(|r| UdpHeld { at: std::net::Ipv4Addr::UNSPECIFIED, port: port(r[5]), pid: r[13] })); // network: not a socket (as above)
    held
}

#[cfg(target_os = "macos")]
pub(crate) fn tcp_held() -> Vec<UdpHeld> {
    orbiters_core::mac_ports::tcp().into_iter().map(|h| UdpHeld { at: h.at, port: h.port, pid: h.pid }).collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn tcp_held() -> Vec<UdpHeld> {
    Vec::new()
}

/// The name of a program that runs, without its `.exe`; none: gone, or not for us to know.
#[cfg(windows)]
pub(crate) fn program_name(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: the process is opened to read its program's name into a buffer of the size said, and closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buffer.as_mut_ptr()), &mut size);
        let _ = windows::Win32::Foundation::CloseHandle(process);
        read.ok()?;
    }
    let path = String::from_utf16_lossy(&buffer[..size as usize]);
    std::path::Path::new(&path).file_stem().map(|f| f.to_string_lossy().into_owned())
}

/// (Another user's is not for us to know.)
#[cfg(target_os = "macos")]
pub(crate) fn program_name(pid: u32) -> Option<String> {
    orbiters_core::mac_process::executable(pid)?.rsplit('/').next().filter(|name| !name.is_empty()).map(Into::into)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn program_name(_pid: u32) -> Option<String> {
    None
}

/// Whether a route could listen on `port` of this computer now: the socket is opened and closed again. The system refuses it beside a
/// program that listens on every address, whoever's it is.
#[cfg(target_os = "macos")]
pub(crate) fn may_listen(port: u16) -> bool {
    std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, port)).is_ok()
}

/// (Windows would let it in beside such a program: its table alone says who is there.)
#[cfg(not(target_os = "macos"))]
pub(crate) fn may_listen(_port: u16) -> bool {
    true
}

/// Which process holds each UDP port.
#[cfg(windows)]
pub(crate) fn udp_owners() -> HashMap<u16, u32> {
    let table = port_table(false, 2);
    let count = (table[0] as usize).min((table.len() - 1) / 3);
    table[1..1 + count * 3].as_chunks::<3>().0.iter().map(|r| (u16::from_be((r[1] & 0xFFFF) as u16), r[2])).collect()
}

/// (On a Mac the game's ports are the engine's, whose processes are not VRChat's: nothing is concluded from them.)
#[cfg(not(windows))]
pub(crate) fn udp_owners() -> HashMap<u16, u32> {
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_follows_the_persons_vrchat_and_skips_the_marked_ones() {
        let dir = std::env::temp_dir().join(format!("orbiters-sides-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let person = dir.join("output_log_2026-11-15_01-00-00.txt");
        let side = dir.join("output_log_2026-11-15_01-08-16.txt");
        let unknown_side = dir.join("output_log_2026-11-15_01-09-00.txt");
        std::fs::write(&person, "t Debug      -  Launching with args: 1\nt Debug      -  Arg: C:\\VRChat.exe\n").unwrap();
        std::fs::write(&side, "").unwrap();
        std::fs::write(&unknown_side, "t Debug      -  Launching with args: 2\nt Debug      -  Arg: x\nt Debug      -  Arg: --osc=9020:127.0.0.1:9021\n").unwrap();
        let sides = Sides::default();
        assert!(!sides.skips_log(&person) && !sides.skips_log(&side), "no mark: nothing is skipped");
        sides.put(SideMark { session: "p1-a".into(), profile: 1, osc_in: 9010, osc_out: 9011, pid: Some(20420), log: Some(side.clone()), query: None });
        sides.put(SideMark { session: "p2-b".into(), profile: 2, osc_in: 9020, osc_out: 9021, pid: Some(41760), log: None, query: None });
        assert!(sides.skips_log(&side), "known");
        assert!(sides.skips_log(&unknown_side), "its --osc names a mark's ports");
        assert!(!sides.skips_log(&person));
        assert_eq!(sides.app_pid(&[20420, 41760, 5000]), Some(5000), "the person's");
        assert_eq!(sides.app_pid(&[20420, 41760]), None, "only marked ones run: the app follows none");
        assert!(sides.lend(Some("p1-a")));
        assert!(!sides.lend(Some("p2-b")), "one picture at a time");
        assert_eq!(sides.app_pid(&[20420, 41760, 5000]), Some(20420), "lent");
        assert!(!sides.skips_log(&side), "lent: followed");
        assert!(sides.lend(None));
        assert!(sides.skips_log(&side));
        sides.remove("p1-a");
        assert!(sides.skips_log(&unknown_side));
        sides.remove("p2-b");
        assert!(!sides.skips_log(&unknown_side), "gone");
        // A brand-new log without its arguments yet, while a marked VRChat starts.
        let fresh = dir.join("output_log_2026-11-15_01-10-00.txt");
        std::fs::write(&fresh, "t Debug      -  Launching with").unwrap();
        sides.launching(true);
        assert!(sides.skips_log(&fresh));
        sides.launching(false);
        assert!(!sides.skips_log(&fresh));
        std::fs::remove_dir_all(dir).ok();
    }

    fn run(pid: u32, started: u64, driver: Driver) -> VrchatRun {
        VrchatRun { pid, started_ns: BornNs::of_ns(started * 1_000_000_000), profile: 0, profile_known: true, log: None, osc_in: VRCHAT_OSC_IN, query: None, account_sure: true, log_sure: true, account: None, signed_out: false, one_profile: true, world: None, travels: Default::default(), desktop: None, camera: None, driver }
    }

    /// A person's two VRChats, nobody else on the computer: the one on VRChat's own ports, else the last started, until they
    /// choose the other; the choice goes with the VRChat it named.
    #[test]
    fn a_person_with_two_vrchats_is_followed_on_the_one_they_choose() {
        let sides = Sides::default();
        assert_eq!(sides.app_pid(&[5]), Some(5), "before the roster: the one that runs");
        sides.set_roster(vec![run(5, 10, Driver::Person), VrchatRun { osc_in: 9010, profile: 1, ..run(6, 20, Driver::Person) }]);
        assert_eq!(sides.target().map(|t| t.pid), Some(5), "on VRChat's own ports");
        sides.choose(Some(6));
        assert_eq!((sides.target().map(|t| t.pid), sides.person_target().map(|t| t.pid), sides.app_pid(&[5, 6])), (Some(6), Some(6), Some(6)));
        sides.choose(Some(99));
        assert_eq!(sides.chosen(), None, "one that does not run is not chosen");
        sides.choose(Some(6));
        sides.set_roster(vec![run(5, 10, Driver::Person)]);
        assert_eq!((sides.chosen(), sides.target().map(|t| t.pid)), (None, Some(5)), "the chosen one closed");
        // Two on their own ports: the one started last.
        assert_eq!(default_target(&[run(5, 10, Driver::Person), run(7, 30, Driver::Person)]).map(|r| r.pid), Some(7));
        // One left running from before is never theirs, alone or not.
        assert_eq!(default_target(&[run(8, 40, Driver::Left)]).map(|r| r.pid), None);
        // With one VRChat known, every datagram is taken, whoever sent it.
        assert!(takes_datagram(&sides, Some(5), Some(5), b"x") && takes_datagram(&sides, None, Some(5), b"x"));
        assert!(takes_datagram(&sides, Some(1234), Some(5), b"x"), "another OSC program of theirs");
    }
}
