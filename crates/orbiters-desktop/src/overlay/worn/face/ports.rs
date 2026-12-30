//! Faces that come through a port of this computer: Steam Link's, PICO Connect's, ALVR's, Project Babble's, and whatever VRCFaceTracking
//! has, which is every other headset there is a module for.
//!
//! All of them send to a port that somebody else is there for: VRChat, or VRCFaceTracking's module for them. So a port is held only while
//! that somebody is not running ([`open`]), and let go of within a tenth of a second after it starts: VRChat asks for its own seconds
//! later, and VRCFaceTracking begins its modules after its window. Taken by another, a port is left to it. They are this computer's own
//! ports, which nothing on a network reaches, so that no firewall asks. Nothing is sent, announced or set anywhere.
//!
//! It is a thread of its own, there only while the avatar is worn and nothing finer tells the whole face; the drawing takes what it has.
use super::read::{self, Args, Babble, Osc, Seen, Tongue};
use super::FaceFrom;
use orbiters_core::locks::*;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::Thread;
use std::time::{Duration, Instant};

/// How what comes in at a port is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Speech {
    Osc,
    Alvr,
    Pico,
    /// PICO's older packets.
    PicoOlder,
    Babble,
}

/// VRChat's own port, first; then those of VRCFaceTracking's modules for Steam Link, ALVR, PICO Connect (two) and Project Babble.
static PORTS: [(u16, Speech); 6] =
    [(9000, Speech::Osc), (9015, Speech::Osc), (0xA1F7, Speech::Alvr), (29765, Speech::Pico), (29763, Speech::PicoOlder), (8888, Speech::Babble)];

/// Whether VRChat's own port is among them. Off: whatever holds it as VRChat asks for it leaves VRChat without OSC for its whole session, and its
/// window, by which [`open`] knows it, may come after that. Losing that is worse than a face source missing.
pub const VRCHATS_PORT: bool = false;

/// Which of the two others run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Runs {
    vrchat: bool,
    vrcft: bool,
}

/// What may be held: nothing beside VRChat; beside VRCFaceTracking what it sends to VRChat, which is not there.
fn open(runs: Runs) -> &'static [(u16, Speech)] {
    match runs {
        Runs { vrchat: true, .. } => &[],
        Runs { vrcft: true, .. } if VRCHATS_PORT => &PORTS[..1],
        Runs { vrcft: true, .. } => &[],
        _ if VRCHATS_PORT => &PORTS,
        _ => &PORTS[1..],
    }
}

/// By their windows, hidden or not: two microseconds, where a look at every process takes ten milliseconds and more.
#[cfg(windows)]
pub fn vrcft_runs() -> bool {
    use windows::core::w;
    // SAFETY: a plain query by name.
    unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(windows::core::PCWSTR::null(), w!("VRCFaceTracking")) }.is_ok()
}
#[cfg(windows)]
pub fn vrchat_runs() -> bool {
    use windows::core::w;
    // SAFETY: as above.
    unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(w!("UnityWndClass"), w!("VRChat")) }.is_ok()
}
/// For how long the VRChat that runs has run. None: there is none.
#[cfg(windows)]
pub fn vrchat_runs_for() -> Option<std::time::Duration> {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let mut pid = 0;
    // SAFETY: a plain query by name, and a number of this frame.
    unsafe { GetWindowThreadProcessId(FindWindowW(w!("UnityWndClass"), w!("VRChat")).ok()?, Some(&mut pid)) };
    // (Not known: for long.)
    Some(orbiters_core::start_trace::born_of(pid).map_or(std::time::Duration::MAX, |born| born.elapsed().unwrap_or_default()))
}
#[cfg(not(windows))]
pub fn vrcft_runs() -> bool {
    false
}
/// (The avatar is worn on Windows alone: nothing is held elsewhere.)
#[cfg(not(windows))]
fn vrchat_runs() -> bool {
    true
}

/// Who says it, those that say it best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Voice {
    Osc(Tongue),
    Alvr,
    Pico,
    Babble,
}
const VOICES: [Voice; 7] =
    [Voice::Osc(Tongue::SteamLink), Voice::Pico, Voice::Alvr, Voice::Osc(Tongue::Face), Voice::Osc(Tongue::Avatar), Voice::Osc(Tongue::Eyes), Voice::Babble];

/// One of them, and when it said each part of a face: the mouth, the lids, the look.
#[derive(Clone, Copy, Default)]
struct Heard {
    seen: Seen,
    /// It said something since it was last looked at.
    news: bool,
    said: [Option<f64>; 3],
    /// Since when that part has been the same.
    moved: [Option<f64>; 3],
}

impl Heard {
    /// Said no more for this long, seconds, a part is not told.
    const STOPPED: f64 = 1.0;
    /// Nor is one that never moves: a headset that sees only eyes sends a mouth too, one at rest, and a program without its headset a whole face.
    /// A real one is never still.
    const STILL: f64 = 10.0;

    fn hear(&mut self, now: f64, s: Seen) {
        let parts = [s.mouth, s.lids, s.gaze.is_some()];
        // Those this one does not have stay as they were.
        let mut all = s;
        all.fill(&self.seen);
        let differs = all.differs(&self.seen);
        for i in 0..3 {
            if parts[i] {
                self.said[i] = Some(now);
                if differs[i] {
                    self.moved[i] = Some(now);
                }
            }
        }
        self.seen = all;
    }

    fn now(&self, now: f64) -> Seen {
        let lately = |at: Option<f64>, long: f64| at.is_some_and(|at| now - at < long);
        let [mouth, lids, look] = std::array::from_fn(|i| lately(self.said[i], Self::STOPPED) && lately(self.moved[i], Self::STILL));
        let from = Seen { mouth: mouth && self.seen.mouth, lids: lids && self.seen.lids, gaze: self.seen.gaze.filter(|_| look), ..self.seen };
        // (Only the parts it has: the others' numbers are old.)
        let mut out = Seen::default();
        out.fill(&from);
        out
    }
}

/// All that comes in, whoever says it.
#[derive(Default)]
struct Voices {
    osc: Osc,
    babble: Babble,
    heard: [Heard; VOICES.len()],
}

impl Voices {
    fn of(&mut self, voice: Voice) -> &mut Heard {
        let i = VOICES.iter().position(|v| *v == voice).unwrap_or(0);
        &mut self.heard[i]
    }

    fn hear(&mut self, speech: Speech, packet: &[u8], now: f64) {
        match speech {
            // Put together of many: looked at once all that waits was heard ([`Self::settle`]).
            Speech::Osc => {
                let mut who = [None; 4];
                let osc = &mut self.osc;
                read::messages(packet, &mut |address: &str, said: &Args| {
                    if let Some(t) = osc.hear(address, said) {
                        who[t as usize] = Some(t);
                    }
                });
                for t in who.into_iter().flatten() {
                    self.of(Voice::Osc(t)).news = true;
                }
            }
            Speech::Babble => {
                let (mut any, babble) = (false, &mut self.babble);
                read::messages(packet, &mut |address: &str, said: &Args| any |= babble.hear(address, said));
                if any {
                    self.of(Voice::Babble).news = true;
                }
            }
            Speech::Alvr => {
                if let Some(s) = read::alvr_packet(packet) {
                    self.of(Voice::Alvr).hear(now, s);
                }
            }
            Speech::Pico | Speech::PicoOlder => {
                if let Some(s) = read::pico_packet(packet, speech == Speech::PicoOlder) {
                    self.of(Voice::Pico).hear(now, s);
                }
            }
        }
    }

    fn settle(&mut self, now: f64) {
        for (voice, heard) in VOICES.iter().zip(&mut self.heard) {
            if std::mem::take(&mut heard.news) {
                match voice {
                    Voice::Osc(t) => heard.hear(now, self.osc.seen(*t)),
                    _ => heard.hear(now, self.babble.seen()),
                }
            }
        }
    }

    /// The face, and who tells it: the first of them, and from the next what it does not see.
    fn now(&self, now: f64, vrcft: bool) -> Option<(FaceFrom, Seen)> {
        let mut out: Option<(FaceFrom, Seen)> = None;
        for (voice, heard) in VOICES.iter().zip(&self.heard) {
            let seen = heard.now(now);
            if !seen.anything() {
                continue;
            }
            super::add(&mut out, from(*voice, vrcft), &seen);
        }
        out
    }
}

fn from(voice: Voice, vrcft: bool) -> FaceFrom {
    match voice {
        Voice::Osc(Tongue::SteamLink) => FaceFrom::SteamLink,
        Voice::Pico => FaceFrom::PicoConnect,
        Voice::Alvr => FaceFrom::Alvr,
        Voice::Babble => FaceFrom::Babble,
        Voice::Osc(_) if vrcft => FaceFrom::VrcFaceTracking,
        // These are VRChat's own messages, which anybody may send it.
        Voice::Osc(_) => FaceFrom::Another,
    }
}

/// The ports held, and what they bring.
struct Ears {
    held: Vec<(u16, Speech, UdpSocket)>,
    voices: Voices,
    /// Until those that were another's are tried again, seconds.
    again: f64,
    packet: Vec<u8>,
}

impl Ears {
    const AGAIN: f64 = 2.0;
    /// The most that is read of one port in one go: Steam Link says each of seventy weights by itself, a hundred times a second.
    const MOST: usize = 2048;

    fn new() -> Self {
        Self { held: vec![], voices: Voices::default(), again: 0.0, packet: vec![0; 65536] }
    }

    /// Holds these and no other.
    fn hold(&mut self, ports: &[(u16, Speech)], now: f64) {
        self.held.retain(|h| ports.contains(&(h.0, h.1)));
        if ports.is_empty() {
            // What was said is of before.
            if self.again != 0.0 {
                (self.voices, self.again) = (Voices::default(), 0.0);
            }
            return;
        }
        if now < self.again {
            return;
        }
        self.again = now + Self::AGAIN;
        for (port, speech) in ports {
            if self.held.iter().any(|h| h.0 == *port) {
                continue;
            }
            // (Another program has it: it is that one's.)
            let Ok(socket) = orbiters_core::osc::hold_loopback(*port) else { continue };
            if socket.set_nonblocking(true).is_ok() {
                self.held.push((*port, *speech, socket));
            }
        }
    }

    /// All that waits. Whether anything did.
    fn listen(&mut self, now: f64) -> bool {
        let mut any = false;
        for (_, speech, socket) in &self.held {
            for _ in 0..Self::MOST {
                // (None left, or an error of a sender's: the next time, then.)
                let Ok(long) = socket.recv(&mut self.packet) else { break };
                any = true;
                self.voices.hear(*speech, &self.packet[..long], now);
            }
        }
        self.voices.settle(now);
        any
    }
}

/// Between the thread and the drawing.
#[derive(Default)]
struct Between {
    ends: AtomicBool,
    /// A mirror shows the face.
    shown: AtomicBool,
    told: Mutex<Option<(FaceFrom, Seen)>>,
}

/// It, for the drawing's thread, which never waits for it.
pub struct Ports {
    /// VRChat runs, as N4N0 found it: beside the thread's own look.
    vrchat: Arc<AtomicBool>,
    listens: Option<(Arc<Between>, Option<Thread>)>,
    /// How long a part of the face has been missing, seconds, up to [`Self::MISSES`].
    misses: f32,
    last: Option<(FaceFrom, Seen)>,
}

impl Ports {
    /// The headset's own data is waited for this long before anything is opened, and this long after it has come back whole all is closed.
    const MISSES: f32 = 2.0;
    /// How often it is looked who runs and whether anybody has begun to send.
    const LOOKS: Duration = Duration::from_millis(100);
    /// How often a face that is shown is read: more often than any headset sees one.
    const READS: Duration = Duration::from_millis(8);

    pub fn new(vrchat: Arc<AtomicBool>) -> Self {
        Self { vrchat, listens: None, misses: 0.0, last: None }
    }

    /// `whole`: a finer source tells all of the face.
    pub fn follow(&mut self, dt: f32, whole: bool, shown: bool) -> Option<&(FaceFrom, Seen)> {
        self.misses = (self.misses + if whole { -dt } else { dt }).clamp(0.0, Self::MISSES);
        if self.misses <= 0.0 {
            self.let_go();
        } else if self.misses >= Self::MISSES && self.listens.is_none() && cfg!(windows) {
            let between = Arc::new(Between::default());
            let (b, vrchat) = (between.clone(), self.vrchat.clone());
            let thread = std::thread::Builder::new().name("worn-face-ports".into()).spawn(move || listen(&b, &vrchat)); // i18n: not shown (a thread's name)
                                                                                                                        // (None: this computer has no more threads to give, and it is not asked again until the face was whole once.)
            self.listens = Some((between, thread.ok().map(|t| t.thread().clone())));
        }
        let (between, _) = self.listens.as_ref()?;
        between.shown.store(shown, Ordering::Relaxed);
        if let Ok(told) = between.told.try_lock() {
            self.last = *told;
        }
        self.last.as_ref()
    }

    /// At once: it is asked to end and wakes up for it.
    pub fn let_go(&mut self) {
        if let Some((between, thread)) = self.listens.take() {
            between.ends.store(true, Ordering::Relaxed);
            if let Some(t) = thread {
                t.unpark();
            }
        }
        (self.last, self.misses) = (None, 0.0);
    }
}
impl Drop for Ports {
    fn drop(&mut self) {
        self.let_go();
    }
}

fn listen(b: &Between, vrchat: &AtomicBool) {
    let began = Instant::now();
    let mut ears = Ears::new();
    let mut runs = Runs { vrchat: true, vrcft: false };
    let mut looked: Option<Instant> = None;
    while !b.ends.load(Ordering::Relaxed) {
        if looked.is_none_or(|l| l.elapsed() >= Ports::LOOKS) {
            looked = Some(Instant::now());
            runs = Runs { vrchat: vrchat.load(Ordering::Relaxed) || vrchat_runs(), vrcft: vrcft_runs() };
        }
        let now = began.elapsed().as_secs_f64();
        ears.hold(open(runs), now);
        let any = ears.listen(now);
        let told = ears.voices.now(now, runs.vrcft);
        let lively = b.shown.load(Ordering::Relaxed) && (any || told.is_some());
        *b.told.locked() = told;
        if lively {
            std::thread::sleep(Ports::READS);
        } else {
            std::thread::park_timeout(Ports::LOOKS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::glam::Vec2;
    use orbiters_character::tracked::Key;

    const NONE: Runs = Runs { vrchat: false, vrcft: false };

    #[test]
    fn beside_vrchat_nothing_is_held_and_its_own_port_never() {
        assert_eq!(open(NONE).len(), PORTS.len() - 1);
        assert!(open(Runs { vrcft: true, ..NONE }).is_empty());
        assert!([NONE, Runs { vrcft: true, ..NONE }].iter().all(|r| open(*r).iter().all(|p| p.0 != 9000)));
        for vrcft in [false, true] {
            assert!(open(Runs { vrchat: true, vrcft }).is_empty());
        }
    }

    fn jaw(open: f32) -> Seen {
        let mut s = Seen { mouth: true, ..Seen::default() };
        s.told[Key::JawOpen] = open;
        s
    }

    #[test]
    fn a_part_is_told_while_it_is_said_and_moves() {
        let mut h = Heard::default();
        assert!(!h.now(0.0).anything());
        // A headset of eyes alone, whose mouth is sent and never moves.
        let eyes = |i: usize| Seen { mouth: true, lids: true, closed: [0.01 * i as f32; 2], ..Seen::default() };
        for i in 1..200 {
            h.hear(0.1 * i as f64, eyes(i));
            let s = h.now(0.1 * i as f64);
            assert!(s.lids && !s.mouth && s.gaze.is_none(), "{i}");
        }
        assert!(!h.now(21.5).anything(), "it says no more");
        // A mouth that stood open and stands so still is nobody's after a while, and somebody's as soon as it moves.
        let mut h = Heard::default();
        for i in 0..150 {
            h.hear(0.1 * i as f64, jaw(0.4));
        }
        assert!(!h.now(14.9).mouth);
        h.hear(15.0, jaw(0.41));
        assert_eq!(h.now(15.0).told[Key::JawOpen], 0.41);
    }

    #[test]
    fn what_one_does_not_see_comes_from_the_next() {
        let mut v = Voices::default();
        let look = [Vec2::new(3.0, 1.0); 2];
        v.of(Voice::Osc(Tongue::Eyes)).hear(1.0, Seen { gaze: Some(look), lids: true, closed: [0.2; 2], ..Seen::default() });
        assert_eq!(v.now(1.0, true).unwrap().0, FaceFrom::VrcFaceTracking);
        assert_eq!(v.now(1.0, false).unwrap().0, FaceFrom::Another);
        v.of(Voice::Babble).hear(1.0, jaw(0.7));
        let (from, s) = v.now(1.1, false).unwrap();
        assert!(from == FaceFrom::Another && s.whole() && s.told[Key::JawOpen] == 0.7 && s.gaze == Some(look));
        v.of(Voice::Osc(Tongue::SteamLink)).hear(1.0, jaw(0.1));
        let (from, s) = v.now(1.1, false).unwrap();
        assert!(from == FaceFrom::SteamLink && s.whole() && s.told[Key::JawOpen] == 0.1);
        assert!(v.now(2.5, false).is_none());
    }

    /// On a port of the system's choice: those above are never touched by a test.
    #[test]
    fn a_port_is_read_and_given_back_and_one_of_anothers_is_left_to_it() {
        let theirs = orbiters_core::osc::hold_loopback(0).unwrap();
        let taken = [(theirs.local_addr().unwrap().port(), Speech::Babble)];
        let mut e = Ears::new();
        e.hold(&taken, 0.0);
        assert!(e.held.is_empty());
        drop(theirs);
        e.hold(&taken, 1.0);
        assert!(e.held.is_empty(), "not asked for all the time");
        e.hold(&taken, 3.0);
        assert_eq!(e.held.len(), 1);
        assert!(orbiters_core::osc::hold_loopback(taken[0].0).is_err(), "it is held for this program alone");
        assert!(!e.listen(3.0));
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        let said = rosc::OscPacket::Message(rosc::OscMessage { addr: "/jawOpen".into(), args: vec![rosc::OscType::Float(0.5)] });
        sender.send_to(&rosc::encoder::encode(&said).unwrap(), ("127.0.0.1", taken[0].0)).unwrap();
        let began = Instant::now();
        while !e.listen(3.1) {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        let (from, s) = e.voices.now(3.1, false).unwrap();
        assert!(from == FaceFrom::Babble && s.told[Key::JawOpen] == 0.5);
        // VRChat starts: it is free at once, and nothing is told.
        e.hold(open(Runs { vrchat: true, vrcft: false }), 3.2);
        assert!(orbiters_core::osc::hold_loopback(taken[0].0).is_ok() && e.voices.now(3.2, false).is_none());
    }

    #[test]
    fn nobody_listens_while_the_headset_tells_all() {
        let mut p = Ports::new(Arc::new(AtomicBool::new(true)));
        for _ in 0..100 {
            assert!(p.follow(0.1, true, true).is_none());
        }
        assert!(p.listens.is_none());
        // (VRChat runs, for all it is told: the thread that begins holds nothing.)
        for _ in 0..25 {
            assert!(p.follow(0.1, false, true).is_none());
        }
        assert_eq!(p.listens.is_some(), cfg!(windows));
        for _ in 0..25 {
            p.follow(0.1, true, true);
        }
        assert!(p.listens.is_none());
    }
}
