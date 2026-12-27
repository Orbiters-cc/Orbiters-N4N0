//! Camera-scoped consumers. No browser or shared QR page actions run here.
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::picture_scan::{Scan, Stays, Taken, KEEP_FOR, MODE_TAKES, POLL, SCAN_FOR, WRITTEN_WITHIN};
use super::{Controller, Shared, CAMERA_MODE, CAMERA_STREAMING, STREAM_MODE, STREAM_OWNER_QR};
use orbiters_core::osc::OscValue;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The demo avatar the camera's tile puts on: a build may name another (`ORBITERS_N4N0_DEMO_AVATAR`); otherwise the public N4N0 demo
/// avatar the world notice offers ([`super::notice_switch::DEMO_AVATAR_ID`]). Until batch 1209 nothing named it and the switch was never
/// offered.
pub const DEMO_AVATAR: Option<&str> = match option_env!("ORBITERS_N4N0_DEMO_AVATAR") {
    Some(id) => Some(id),
    None => Some(super::notice_switch::DEMO_AVATAR_ID),
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Qr {
    #[default]
    Off,
    Looking,
    NoStream,
    Found {
        url: String,
    },
    Error(String),
    /// Still looking: a code is in view but could not be read (cut by the picture's edge, or not clear yet).
    Seen(orbiters_n4n0::QrGlimpse),
    /// Still looking: a code was read but holds no web link (Wi-Fi, text, an app's link): said, not opened.
    NotALink,
    /// Looking still, and a picture of the code is asked for or was read ([`by_pictures`]).
    Pictures(ByPicture),
}

/// How the look for a code in the person's pictures goes (batch 1237, [`super::picture_scan`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ByPicture {
    /// The live reading has not found one yet: a picture is asked for; the next one taken is read.
    #[default]
    Take,
    /// One was asked of VRChat, or is being read.
    Reading,
    /// The last one has no code: it stays; the next is read.
    NoCode,
    /// The last one's code holds no web link: it stays too.
    NotALink,
}

/// The picture a code was read in, and where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedPicture {
    pub id: u64,
    pub fate: Fate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fate {
    /// To the Recycle Bin in a moment, unless kept ([`super::picture_scan::KEEP_FOR`]).
    Going,
    /// On its way: too late to keep it from here.
    Moving,
    Kept,
    InTheBin,
    /// It could not go, or was no longer the picture that was read.
    Stays,
}

/// Reading codes from the pictures taken is held back until it was seen working in VRChat (2026-12-25): without it the QR code button is as it was
/// before batch 1237, words and second press included, since everything else of it follows from [`by_pictures`]. A developer turns it on for one run
/// with `ORBITERS_QR_PICTURES=1`.
fn pictures_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| std::env::var("ORBITERS_QR_PICTURES").is_ok_and(|v| v == "1"));
    #[cfg(test)]
    let on = on || TEST_PICTURES.get();
    on
}
#[cfg(test)]
thread_local! {
    /// On for the test that sets it, on its own thread; every other test has the button as it is released.
    pub(crate) static TEST_PICTURES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Whether the QR code button also reads the pictures taken with VRChat's camera (the owner: an avatar without N4N0), beside its stream: not while
/// something records, which needs the stream on. Held back for now ([`pictures_on`]).
pub fn by_pictures(snap: &crate::state::Snapshot) -> bool {
    pictures_on() && cfg!(windows) && snap.worn_kit == Some(false) && snap.capture.state == crate::state::CaptureState::Idle && snap.video_rec.state == crate::state::VideoRecState::Idle
}
/// The camera's Links button (batch 1215): one read of what the camera sees, on a press; the links in it, for the person to pick
/// one. Nothing opens without that pick, and what opens goes the QR code's way ([`Controller::camera_link_open`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Links {
    #[default]
    Off,
    /// The text reader is being downloaded (the first time only): bytes done of all.
    Downloading { done: u64, total: u64 },
    /// A picture of the camera taken, its text being read.
    Reading,
    /// The links read, in reading order.
    Found(Vec<orbiters_n4n0_core::links::ReadLink>),
    /// Read, and no link in it: how many lines of text were (none: no text in view). Said for [`LINKS_SAID_FOR`].
    NoLink { lines: u32 },
    /// VRChat's camera sends no picture.
    NoStream,
    /// The read could not be made: why. Said for [`LINKS_SAID_FOR`].
    Error(String),
}

/// How long a read with no link (or one that failed) is said before the button is as it was.
pub const LINKS_SAID_FOR: std::time::Duration = std::time::Duration::from_secs(8);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Demo {
    #[default]
    Idle,
    Busy,
    Done,
    Error(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub qr: Qr,
    pub demo: Demo,
    pub demo_avatar: Option<String>,
    pub qr_generation: u64,
    /// The scan under way reads the pictures taken too ([`by_pictures`]): a press of its button takes one.
    #[serde(default)]
    pub qr_pictures: bool,
    #[serde(default)]
    pub links: Links,
    #[serde(default)]
    pub links_generation: u64,
    /// The picture the links shown were read in, when they come from one ([`Qr::Pictures`]).
    #[serde(default)]
    pub picture: Option<ScannedPicture>,
}
impl Default for Status {
    fn default() -> Self {
        Self { qr: Qr::Off, demo: Demo::Idle, demo_avatar: DEMO_AVATAR.map(str::to_owned), qr_generation: 0, qr_pictures: false, links: Links::Off, links_generation: 0, picture: None }
    }
}

/// What a read of the camera's picture comes to: its links, or that it has none.
fn links_of(read: Result<crate::camera_links::Read, String>) -> Links {
    match read {
        Ok(read) => {
            let found = orbiters_n4n0_core::links::links_in(&read.lines);
            if found.is_empty() { Links::NoLink { lines: read.lines.len() as u32 } } else { Links::Found(found) }
        }
        Err(why) => Links::Error(why),
    }
}
fn scan_event(state: &mut Qr, event: orbiters_n4n0::QrSeen) {
    use orbiters_n4n0::QrSeen;
    match event {
        QrSeen::Code(url) => {
            *state = match orbiters_n4n0_core::qr::web_link(&url) {
                Ok(url) => Qr::Found { url },
                // Read, but nothing to open: said rather than nothing at all (K-qr-detect).
                Err(_) => Qr::NotALink,
            };
        }
        QrSeen::Camera(on) if !matches!(state, Qr::Found { .. }) => *state = if on { Qr::Looking } else { Qr::NoStream },
        QrSeen::Glimpse(seen) if matches!(state, Qr::Looking | Qr::Seen(_) | Qr::NotALink) => {
            *state = seen.map_or(Qr::Looking, Qr::Seen);
        }
        QrSeen::Failed(e) => *state = Qr::Error(e),
        _ => {}
    }
}
/// Still looking, whichever way.
fn looking(state: &Qr) -> bool {
    matches!(state, Qr::Looking | Qr::NoStream | Qr::Seen(_) | Qr::NotALink | Qr::Pictures(_))
}

/// What the live reading says, in a scan that reads pictures too (`asked`: one is asked for already). A code it reads ends the scan as ever; what is
/// said of a picture is not undone by the stream stopping while that picture is taken, nor the scan by the live reading failing.
fn live_event(state: &mut Qr, event: orbiters_n4n0::QrSeen, asked: bool) {
    use orbiters_n4n0::QrSeen;
    match (&*state, &event) {
        (Qr::Pictures(_), QrSeen::Code(url)) if orbiters_n4n0_core::qr::web_link(url).is_err() => return,
        (Qr::Pictures(ByPicture::Take), QrSeen::Glimpse(Some(seen))) => {
            *state = Qr::Seen(*seen);
            return;
        }
        (Qr::Pictures(_), QrSeen::Camera(_) | QrSeen::Glimpse(_) | QrSeen::Failed(_)) => return,
        (_, QrSeen::Failed(_)) => {
            *state = Qr::Pictures(ByPicture::Take);
            return;
        }
        _ => {}
    }
    scan_event(state, event);
    if asked && matches!(state, Qr::Looking | Qr::NoStream) {
        *state = Qr::Pictures(ByPicture::Take);
    }
}

/// VRChat's camera in Photo mode (`/usercamera/Mode`).
const PHOTO_MODE: i32 = 1;

/// VRChat's camera taken out of its stream for a picture ([`Controller::camera_for_picture`]).
struct Lent {
    mode: i32,
    streaming: bool,
    /// The live reading had it, and gets it back.
    live: bool,
    /// It was in Stream mode of the person's own choice: Photo mode is only for this picture.
    switched: bool,
    until: Instant,
}

/// The Spout sender the camera's scan reads: VRChat's camera's (empty). A debug build reads the one named in
/// `qr-test-sender.txt` in its logs' folder when there is one: the sandbox shows a code there (K-qr-page), the rest of the path
/// (scan, page, laser) being the real one. Release builds never read it.
#[cfg(not(test))]
fn test_sender() -> String {
    if !cfg!(debug_assertions) {
        return String::new();
    }
    std::fs::read_to_string(orbiters_core::paths::logs_dir().join("qr-test-sender.txt")).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn begin_demo(state: &mut crate::state::Snapshot) -> bool {
    if !state.can_switch_demo_avatar() {
        return false;
    }
    state.camera_tools.demo = Demo::Busy;
    true
}
impl Controller {
    pub fn camera_qr(self: &Shared, active: bool) {
        let mut scan = self.camera_scan.locked();
        scan.take();
        self.update(|s| {
            s.camera_tools.qr_generation += 1;
            s.camera_tools.qr = if active { Qr::Looking } else { Qr::Off };
            s.camera_tools.qr_pictures = false;
        });
        if !active {
            self.release_camera_stream(1);
            return;
        }
        if self.require_live_camera().is_err() {
            self.update(|s| s.camera_tools.qr = Qr::NoStream);
            self.release_camera_stream(1);
            return;
        }
        let values = self.camera_values();
        if self.view().camera_open_said != Some(true) || !values.iter().any(|(p,v)|p==super::CAMERA_MODE && matches!(v,orbiters_core::osc::OscValue::Int(m) if *m != 0)) {
            self.release_camera_stream(1); self.update(|s|s.camera_tools.qr=Qr::NoStream); return;
        }
        // What else reads the stream keeps it: no picture is taken then, and the live reading is as ever.
        let pictures = by_pictures(&self.view()) && !self.camera_stream_owners.locked().iter().enumerate().any(|(owner, on)| *on && owner != STREAM_OWNER_QR);
        if !self.acquire_camera_stream(1, &values) { self.update(|s|s.camera_tools.qr=Qr::NoStream); return; }
        let generation = self.view().camera_tools.qr_generation;
        // Pictures are read beside it; whichever finds a code first ends the scan.
        let asked = Arc::new(AtomicBool::new(false));
        if pictures {
            self.scan_pictures(generation, asked.clone());
        }
        let weak = std::sync::Arc::downgrade(self);
        let events: orbiters_n4n0::QrEvents = Box::new(move |event| {
            if let Some(ctl) = weak.upgrade() {
                let mut scan=ctl.camera_scan.locked();
                let mut finished = false;
                ctl.update(|s| {
                    if s.camera_tools.qr_generation == generation && looking(&s.camera_tools.qr) {
                        if s.camera_tools.qr_pictures {
                            live_event(&mut s.camera_tools.qr, event, asked.load(Ordering::Acquire));
                        } else {
                            scan_event(&mut s.camera_tools.qr, event);
                        }
                        finished = matches!(s.camera_tools.qr, Qr::Found { .. } | Qr::Error(_));
                    }
                });
                if finished { scan.take(); ctl.release_camera_stream(1); }
            }
        });
        #[cfg(test)]
        { *self.test_qr_events.lock().unwrap() = Some(events); return; }
        #[cfg(not(test))]
        match crate::qr::start(test_sender(), events) {
            Ok(handle) => *scan = Some(handle),
            Err(e) if pictures => orbiters_core::log_info!("camera pictures: no live reading beside them ({e})", e = e), // i18n: not shown (a log's line)
            Err(e) => { self.update(|s| s.camera_tools.qr = Qr::Error(e)); self.release_camera_stream(1); },
        }
    }

    /// The look for a code in the pictures VRChat takes, beside the live reading of scan `generation`: every new one is read, until either way has a
    /// link, the scan is stopped, VRChat's camera closes, or [`SCAN_FOR`]. None is taken unasked: after [`super::picture_scan::LIVE_FIRST`] one is asked for in words
    /// (`asked`), and a press of the button takes one ([`Controller::camera_picture_take`]).
    fn scan_pictures(self: &Shared, generation: u64, asked: Arc<AtomicBool>) {
        let set = move |ctl: &Shared, to: Qr| {
            let mut set = false;
            ctl.update(|s| {
                if s.camera_tools.qr_generation == generation && looking(&s.camera_tools.qr) {
                    s.camera_tools.qr = to.clone();
                    set = true;
                }
            });
            set
        };
        // The scan ends here: the live reading with it, and the camera is as it was. Not when it ended another way meanwhile.
        let end = move |ctl: &Shared| {
            let mut scan = ctl.camera_scan.locked();
            let ended = set(ctl, Qr::Off);
            if ended {
                scan.take();
                ctl.release_camera_stream(STREAM_OWNER_QR);
            }
            ended
        };
        #[cfg(not(test))]
        let folders = orbiters_core::visited::screenshot_dirs_with(&[]);
        #[cfg(test)]
        let folders: Vec<_> = self.test_pictures.lock().unwrap().iter().map(|(pictures, _)| pictures.clone()).collect();
        let log = self.view().vrchat.world.log_file.clone();
        let weak = Arc::downgrade(self);
        let run = move || {
            let began = Instant::now();
            let Some(mut scan) = log.and_then(|log| Scan::begin(&folders, &orbiters_core::now_local_for_names()[..7], &log)) else {
                // Which pictures are new cannot be known: the live reading goes on alone, and a press stops it.
                orbiters_core::log_info!("camera pictures: VRChat's log cannot be read, only the live reading"); // i18n: not shown (a log's line)
                return;
            };
            if let Some(ctl) = weak.upgrade() {
                ctl.update(|s| if s.camera_tools.qr_generation == generation && looking(&s.camera_tools.qr) { s.camera_tools.qr_pictures = true });
            }
            // Named by VRChat's log and not whole on the disk yet.
            let mut waiting: Vec<(std::path::PathBuf, Instant)> = Vec::new();
            let mut lent: Option<Lent> = None;
            loop {
                std::thread::sleep(POLL);
                let Some(ctl) = weak.upgrade() else { return };
                let view = ctl.view();
                if view.camera_tools.qr_generation != generation || !looking(&view.camera_tools.qr) || (began.elapsed() >= SCAN_FOR && end(&ctl)) {
                    if let Some(lent) = lent {
                        ctl.take_camera_back(lent, generation);
                    }
                    return;
                }
                let wanted = ctl.camera_picture_asked.compare_exchange(generation, 0, Ordering::AcqRel, Ordering::Acquire).is_ok();
                if wanted || began.elapsed() >= ctl.camera_picture_pace.locked()[0] {
                    asked.store(true, Ordering::Release);
                    if matches!(view.camera_tools.qr, Qr::Looking | Qr::NoStream) {
                        set(&ctl, Qr::Pictures(ByPicture::Take));
                    }
                }
                if wanted && lent.is_none() {
                    set(&ctl, Qr::Pictures(ByPicture::Reading));
                    lent = ctl.camera_for_picture(generation);
                    if lent.is_none() {
                        set(&ctl, Qr::Pictures(ByPicture::Take));
                    }
                }
                waiting.extend(scan.named().into_iter().map(|path| (path, Instant::now())));
                let mut later = Vec::new();
                let mut came = false;
                for (path, since) in std::mem::take(&mut waiting) {
                    let taken = match scan.is_new(&path) {
                        Ok(()) => {
                            set(&ctl, Qr::Pictures(ByPicture::Reading));
                            scan.read(&path)
                        }
                        Err(Stays::Gone) => None,
                        Err(_) => continue,
                    };
                    match taken {
                        None if since.elapsed() < WRITTEN_WITHIN => later.push((path, since)),
                        None => {
                            set(&ctl, Qr::Pictures(ByPicture::Take));
                        }
                        Some(taken) if taken.links.is_empty() => {
                            came = true;
                            set(&ctl, Qr::Pictures(if taken.code { ByPicture::NotALink } else { ByPicture::NoCode }));
                        }
                        Some(taken) => {
                            // Ended while it was read (stopped, or the live reading was first): nothing is offered, and the picture stays.
                            let first = end(&ctl);
                            if let Some(lent) = lent {
                                ctl.take_camera_back(lent, generation);
                            }
                            if first {
                                ctl.offer_picture(&taken, generation);
                                drop(ctl);
                                Self::picture_goes(&weak, generation, &taken, &scan);
                            }
                            return;
                        }
                    }
                }
                waiting = later;
                // Its picture was read, or did not come: live again.
                if let Some(back) = lent.take_if(|l| came || (waiting.is_empty() && Instant::now() >= l.until)) {
                    ctl.take_camera_back(back, generation);
                    if !came && ctl.view().camera_tools.qr == Qr::Pictures(ByPicture::Reading) {
                        set(&ctl, Qr::Pictures(ByPicture::Take));
                    }
                }
            }
        };
        std::thread::Builder::new().name("camera-pictures".into()).spawn(run).or_log("a thread could not be started");
    }

    /// The QR code button pressed again while its scan reads pictures too: one is taken (by the scan's own thread: VRChat is asked how its camera is).
    pub fn camera_picture_take(&self) {
        let view = self.view();
        let tools = &view.camera_tools;
        if tools.qr_pictures && looking(&tools.qr) {
            self.camera_picture_asked.store(tools.qr_generation, Ordering::Release);
        }
    }

    /// Takes a picture with VRChat's camera for scan `generation`. The camera takes none in Stream mode, which the live reading needs: it goes back to
    /// the mode it was in first (Photo mode, if that was Stream), until [`Controller::take_camera_back`]. `None`: none was taken.
    fn camera_for_picture(self: &Shared, generation: u64) -> Option<Lent> {
        let values = self.camera_values();
        let now = values.iter().find_map(|(p, v)| match v { OscValue::Int(m) if p == CAMERA_MODE => Some(*m), _ => None });
        let live = now.is_none_or(|mode| mode == STREAM_MODE);
        let (mode, streaming);
        {
            let _scan = self.camera_scan.locked();
            let view = self.view();
            if view.camera_tools.qr_generation != generation || !looking(&view.camera_tools.qr) || view.camera_open_said != Some(true) || now == Some(0) {
                return None;
            }
            if self.camera_stream_owners.locked().iter().enumerate().any(|(owner, on)| *on && owner != STREAM_OWNER_QR) {
                return None;
            }
            // How it was before the live reading; or as it is, when the person has chosen another mode since.
            let before = self.camera_before.locked().filter(|_| live);
            mode = before.map(|b| b.mode).or(now)?;
            streaming = before.map_or_else(|| values.iter().any(|(p, v)| p == CAMERA_STREAMING && v.truthy()), |b| b.streaming);
            self.release_camera_stream(STREAM_OWNER_QR);
        }
        let switched = mode == STREAM_MODE;
        if switched {
            self.camera_mode_command(PHOTO_MODE);
            let _ = self.with_osc(|o| o.send(CAMERA_MODE, vec![rosc::OscType::Int(PHOTO_MODE)]));
        }
        if live {
            std::thread::sleep(MODE_TAKES);
        }
        if self.view().camera_open_said == Some(true) {
            let _ = self.with_osc(|o| o.send("/usercamera/Capture", vec![rosc::OscType::Bool(true)]));
        }
        Some(Lent { mode, streaming, live, switched, until: Instant::now() + self.camera_picture_pace.locked()[1] })
    }

    /// After that picture: Stream mode again if it was the person's, and the live reading's stream again if scan `generation` goes on.
    fn take_camera_back(self: &Shared, lent: Lent, generation: u64) {
        if self.view().camera_open_said != Some(true) {
            return;
        }
        if lent.switched {
            self.camera_mode_command(lent.mode);
            let _ = self.with_osc(|o| o.send(CAMERA_MODE, vec![rosc::OscType::Int(lent.mode)]));
            std::thread::sleep(MODE_TAKES);
            let _ = self.with_osc(|o| o.send(CAMERA_STREAMING, vec![rosc::OscType::Bool(lent.streaming)]));
        }
        let _scan = self.camera_scan.locked();
        let view = self.view();
        if lent.live && view.camera_tools.qr_generation == generation && looking(&view.camera_tools.qr) {
            self.acquire_camera_stream(STREAM_OWNER_QR, &[(CAMERA_MODE.into(), OscValue::Int(lent.mode)), (CAMERA_STREAMING.into(), OscValue::Bool(lent.streaming))]);
        }
    }

    /// The links of a picture's codes are offered as the Links button's are; which opens is the person's to pick.
    fn offer_picture(&self, taken: &Taken, id: u64) {
        let links: Vec<_> = taken.links.iter().map(|url| {
            let link = orbiters_n4n0_core::links::ReadLink { url: url.clone(), read: String::new() };
            orbiters_n4n0_core::links::ReadLink { read: link.host().to_string(), url: link.url }
        }).collect();
        orbiters_core::log_info!("camera pictures: {n} codes read ({hosts})", n = links.len(), hosts = links.iter().map(|l| l.host()).collect::<Vec<_>>().join(", ")); // i18n: not shown (a log's line)
        self.update(|s| {
            s.camera_tools.links_generation += 1;
            s.camera_tools.links = Links::Found(links);
            s.camera_tools.picture = Some(ScannedPicture { id, fate: Fate::Going });
        });
    }

    /// [`KEEP_FOR`] later that picture goes to the Recycle Bin, unless it was kept; whatever became of the note meanwhile.
    fn picture_goes(weak: &std::sync::Weak<Controller>, id: u64, taken: &Taken, scan: &Scan) {
        let until = Instant::now() + if cfg!(test) { Duration::from_millis(600) } else { KEEP_FOR };
        while Instant::now() < until {
            std::thread::sleep(POLL.min(until.saturating_duration_since(Instant::now())));
        }
        // Orbiters ends meanwhile: it stays.
        let Some(ctl) = weak.upgrade() else { return };
        let mut goes = false;
        ctl.update(|s| if let Some(p) = s.camera_tools.picture.as_mut().filter(|p| p.id == id && p.fate == Fate::Going) {
            p.fate = Fate::Moving;
            goes = true;
        });
        if !goes {
            return;
        }
        #[cfg(not(test))]
        let went = taken.go(scan, super::video_rec::recycle);
        #[cfg(test)]
        let went = {
            let bin = ctl.test_pictures.lock().unwrap().as_ref().map(|(_, bin)| bin.clone()).expect("a folder for the bin");
            taken.go(scan, |path| Ok(std::fs::rename(path, bin.join(path.file_name().unwrap()))?))
        };
        ctl.update(|s| if let Some(p) = s.camera_tools.picture.as_mut().filter(|p| p.id == id) {
            p.fate = if went { Fate::InTheBin } else { Fate::Stays };
        });
    }

    /// "Keep the picture": while its note still says it will go.
    pub fn camera_picture_keep(&self, id: u64) {
        self.update(|s| if let Some(p) = s.camera_tools.picture.as_mut().filter(|p| p.id == id && p.fate == Fate::Going) {
            p.fate = Fate::Kept;
        });
    }

    /// The camera's Links button: `active`, one read of what VRChat's camera sees now (its stream switched on for it as the QR code's
    /// scan does, and put back after); not, the links shown go (and a read under way is forgotten).
    pub fn camera_links(self: &Shared, active: bool) {
        let mut generation = 0;
        self.update(|s| {
            s.camera_tools.links_generation += 1;
            generation = s.camera_tools.links_generation;
            s.camera_tools.links = if active { Links::Reading } else { Links::Off };
            if active {
                // These links come from the camera, not from the last picture (whose way goes on: [`Controller::picture_goes`]).
                s.camera_tools.picture = s.camera_tools.picture.filter(|p| matches!(p.fate, Fate::Going | Fate::Moving));
            }
        });
        if !active {
            self.release_camera_stream(super::STREAM_OWNER_LINKS);
            return;
        }
        let no_stream = |ctl: &Shared| {
            ctl.release_camera_stream(super::STREAM_OWNER_LINKS);
            ctl.update(|s| if s.camera_tools.links_generation == generation { s.camera_tools.links = Links::NoStream });
        };
        if self.require_live_camera().is_err() {
            return no_stream(self);
        }
        let values = self.camera_values();
        if self.view().camera_open_said != Some(true) || !values.iter().any(|(p, v)| p == super::CAMERA_MODE && matches!(v, orbiters_core::osc::OscValue::Int(m) if *m != 0)) {
            return no_stream(self);
        }
        if !self.acquire_camera_stream(super::STREAM_OWNER_LINKS, &values) {
            return no_stream(self);
        }
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("camera-links".into())
            .spawn(move || {
                let current = |ctl: &Shared| ctl.view().camera_tools.links_generation == generation;
                #[cfg(test)]
                let read = ctl.test_links_read.lock().unwrap().take().unwrap_or_else(|| Err("no read in this test".into())); // i18n: not shown (a test's)
                #[cfg(not(test))]
                let read = {
                    let stop = AtomicBool::new(false);
                    let mut progress = |done: u64, total: u64| {
                        if current(&ctl) {
                            ctl.update(|s| s.camera_tools.links = Links::Downloading { done, total });
                        } else {
                            // The Links button pressed again: nobody waits for the text reader any more.
                            stop.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    };
                    crate::camera_links::read(&test_sender(), &stop, &mut progress)
                };
                let links = links_of(read);
                if let Links::Found(found) = &links {
                    orbiters_core::log_info!("camera links: {n} read ({hosts})", n = found.len(), hosts = found.iter().map(|l| l.host()).collect::<Vec<_>>().join(", ")); // i18n: not shown (a log's line; the service's log, below the overlay's vr-test.log: `layers`)
                }
                ctl.release_camera_stream(super::STREAM_OWNER_LINKS);
                let said = matches!(links, Links::NoLink { .. } | Links::Error(_));
                ctl.update(|s| if s.camera_tools.links_generation == generation { s.camera_tools.links = links });
                if said {
                    std::thread::sleep(LINKS_SAID_FOR);
                    ctl.update(|s| if s.camera_tools.links_generation == generation && matches!(s.camera_tools.links, Links::NoLink { .. } | Links::Error(_)) {
                        s.camera_tools.links = Links::Off;
                    });
                }
                let _ = current;
            })
            .or_log("a thread could not be started");
    }

    /// One of the links the camera read, picked by the person: opened as a QR code's link is (the same check, the same page over the
    /// camera in a headset or the browser on the desktop: `Qr::Found`, which the overlay opens). Only a link of the read shown opens.
    pub fn camera_link_open(self: &Shared, url: &str) -> bool {
        let mut opened = false;
        self.update(|s| {
            let Links::Found(found) = &s.camera_tools.links else { return };
            let Some(link) = found.iter().find(|l| l.url == url) else { return };
            let Ok(url) = orbiters_n4n0_core::qr::web_link(&link.url) else { return };
            s.camera_tools.links_generation += 1;
            s.camera_tools.links = Links::Off;
            s.camera_tools.qr_generation += 1;
            s.camera_tools.qr = Qr::Found { url };
            opened = true;
        });
        if opened {
            // A scan under way stops: the page it would open is open.
            self.camera_scan.locked().take();
            self.release_camera_stream(super::STREAM_OWNER_QR);
        }
        opened
    }

    pub fn switch_demo_avatar(self: &Shared) {
        let Some(id) = DEMO_AVATAR else { return };
        if self.is_capturing() || self.view().capture.state == crate::state::CaptureState::Stopping {
            return;
        }
        let mut start = false;
        self.update(|s| {
            start = begin_demo(s);
        });
        if !start {
            return;
        }
        // The world notice's way (batch 1209): VRChat's API with the person's sign-in when it is the account playing, else OSC's
        // /avatar/change, held as done once VRChat names the avatar (`Controller::avatar_gun_wear`); its failure said as the notice says it.
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("camera-demo-avatar".into())
            .spawn(move || {
                let worn = orbiters_core::vrchat_api::through::carry::pressed(|| ctl.avatar_gun_wear(id, || !ctl.is_capturing()));
                let signed_in = ctl.vrchat_source().direct_available();
                ctl.update(|s| {
                    s.camera_tools.demo = if worn { Demo::Done } else { Demo::Error(super::avatar_gun::Failure::DidNotFollow { signed_in }.says().into()) };
                });
            })
            .or_log("a thread could not be started");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Batch 1209: the demo avatar is asked of VRChat whenever VRChat runs and nothing is recorded, signed in here or not (the API then
    /// OSC, as the world notice's switch); never twice at once.
    #[test]
    fn demo_selection_needs_vrchat_running_and_no_recording() {
        let mut state = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!(state.camera_tools.demo_avatar.as_deref(), Some(super::super::notice_switch::DEMO_AVATAR_ID), "the public demo avatar by default");
        state.vrchat.running = false;
        assert!(!begin_demo(&mut state), "no VRChat to ask");
        assert_eq!(state.camera_tools.demo, Demo::Idle);
        state.vrchat.running = true;
        state.capture.state = crate::state::CaptureState::Recording;
        assert!(!begin_demo(&mut state), "not while a recording runs");
        state.capture.state = crate::state::CaptureState::Idle;
        // Not signed in to VRChat here: OSC asks it.
        assert!(state.vrchat_login.user.is_none());
        assert!(begin_demo(&mut state));
        assert_eq!(state.camera_tools.demo, Demo::Busy);
        assert!(!begin_demo(&mut state), "one switch at a time");
    }
    #[test]
    fn scan_only_accepts_web_links_and_retains_found_result() {
        let mut state = Qr::Looking;
        scan_event(&mut state, orbiters_n4n0::QrSeen::Code("file:///private".into()));
        assert_eq!(state, Qr::NotALink, "a code read that opens nothing is said");
        scan_event(&mut state, orbiters_n4n0::QrSeen::Code("https://example.com/".into()));
        scan_event(&mut state, orbiters_n4n0::QrSeen::Camera(false));
        assert!(matches!(state, Qr::Found { .. }));
    }

    /// Beside the pictures, the live reading still ends the scan with a code; the stream stopping for a picture, a glimpse, or the live reading
    /// failing does not undo what is said of a picture.
    #[test]
    fn the_live_reading_goes_on_beside_the_pictures() {
        use orbiters_n4n0::{QrGlimpse, QrSeen};
        let after = |from: Qr, event: QrSeen, asked: bool| {
            let mut state = from;
            live_event(&mut state, event, asked);
            state
        };
        let (take, reading, no_code) = (Qr::Pictures(ByPicture::Take), Qr::Pictures(ByPicture::Reading), Qr::Pictures(ByPicture::NoCode));
        assert_eq!(after(Qr::Looking, QrSeen::Camera(false), false), Qr::NoStream);
        assert_eq!(after(Qr::Looking, QrSeen::Camera(false), true), take, "a picture can still be taken");
        assert_eq!(after(Qr::Looking, QrSeen::Failed("gone".into()), false), take);
        for said in [&take, &reading, &no_code] {
            assert_eq!(after(said.clone(), QrSeen::Code("https://example.com/".into()), true), Qr::Found { url: "https://example.com/".into() });
            for event in [QrSeen::Camera(false), QrSeen::Camera(true), QrSeen::Glimpse(None), QrSeen::Failed("gone".into()), QrSeen::Code("WIFI:x".into())] {
                assert_eq!(after(said.clone(), event, true), *said);
            }
        }
        assert_eq!(after(take.clone(), QrSeen::Glimpse(Some(QrGlimpse::Unclear)), true), Qr::Seen(QrGlimpse::Unclear));
        assert_eq!(after(reading.clone(), QrSeen::Glimpse(Some(QrGlimpse::Unclear)), true), reading);
        assert_eq!(after(Qr::Seen(QrGlimpse::Unclear), QrSeen::Glimpse(None), true), take);
    }

    /// K-qr-detect: a code seen but not read is said while the scan goes on (cut by the picture's edge, or not clear), and
    /// unsaid when it goes; a found page is never undone by it.
    #[test]
    fn a_glimpsed_code_is_said_until_it_is_read_or_gone() {
        use orbiters_n4n0::{QrGlimpse, QrSeen};
        let mut state = Qr::Looking;
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Cut(None))));
        assert_eq!(state, Qr::Seen(QrGlimpse::Cut(None)));
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Unclear)));
        assert_eq!(state, Qr::Seen(QrGlimpse::Unclear));
        scan_event(&mut state, QrSeen::Glimpse(None));
        assert_eq!(state, Qr::Looking);
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Cut(None))));
        scan_event(&mut state, QrSeen::Code("https://vrcidlinker.com/".into()));
        assert_eq!(state, Qr::Found { url: "https://vrcidlinker.com/".into() });
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Unclear)));
        assert!(matches!(state, Qr::Found { .. }), "a late glimpse does not undo a found page");
    }
}
