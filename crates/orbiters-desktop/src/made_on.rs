//! Where the 3D view of a capture is made: here, or on another of the person's computers (docs/devices-sync.md, "Making a 3D view on another
//! computer"). Read from the snapshot alone, so that the window, the menus and the service say and choose the same. With device sync off, or no
//! other computer able to, every answer here is "here" and none of its words show.

use crate::state::Snapshot;
use orbiters_device_reconstruct::{self as remote, Reason, State};
use orbiters_i18n::{fill, mark, tr};
use std::path::Path;

/// Where the next 3D view is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    /// This computer's own line, by its own rules.
    Here,
    /// The link compares, with the capture's size, and takes the fastest.
    Fastest,
    /// That computer (its id).
    On(String),
}

/// A 3D view under way on another computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Away {
    /// The computer's id: none while they are compared.
    pub device: String,
    pub computer: String,
    pub state: State,
    /// Of the whole way, there and back.
    pub fraction: f32,
    /// Its first, softer picture is here already.
    pub first: bool,
    /// Nothing of it made yet, and this computer has something that comes first: a capture, or a game beside what started by itself.
    pub held: bool,
}

/// Another way to make it, one press from where the line shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// The computer's id, or none: here.
    pub device: Option<String>,
    pub label: String,
}

/// The one line under Reconstruct, and what changes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub line: String,
    pub ways: Vec<Way>,
}

/// The longest a computer's name is said: it comes from another computer.
const NAME_MAX: usize = 22;
const HERE: &str = mark("Make it here");

/// Whether `other` seconds elsewhere are worth it beside `here` seconds: a quarter less, and ten seconds at least.
fn clearly_faster(other: u32, here: u32) -> bool {
    u64::from(other) * 4 <= u64::from(here) * 3 && here.saturating_sub(other) >= 10
}

/// "40 s", "5 min": an estimate, said as roughly as it is known.
pub fn rough(seconds: u32) -> String {
    if seconds < 90 {
        orbiters_i18n::tr!("{count} s", count = seconds.div_ceil(5).max(1) * 5)
    } else {
        orbiters_i18n::tr!("{count} min", count = (seconds + 30) / 60)
    }
}

/// A computer's identity for a press, which names it and never its place in a list: never 0.
pub fn key(id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    h.finish() | 1
}

fn same(a: &Path, b: &Path) -> bool {
    a == b || a.file_name().is_some() && a.file_name() == b.file_name()
}

/// Why a computer could not make it, as one plain sentence.
fn why(reason: Reason) -> &'static str {
    match reason {
        Reason::Offline => mark("The connection to {computer} was lost."),
        Reason::Update => mark("{computer} runs another version of Orbiters - N4N0."),
        Reason::Off => mark("{computer} does not make 3D views for your other computers."),
        Reason::Busy => mark("{computer} is busy with something else."),
        Reason::Playing => mark("{computer} is in a game."),
        Reason::Battery => mark("{computer} runs on its battery."),
        Reason::NoSpace | Reason::SpaceUnknown => mark("There is not enough free space for it on {computer}."),
        Reason::Disk => mark("{computer} could not read or write the files."),
        Reason::Invalid => mark("What came back from {computer} was damaged."),
        Reason::Changed => mark("The capture changed meanwhile."),
        Reason::Stopped => mark("It was stopped on {computer}."),
        Reason::Worker => mark("{computer} could not make it."),
        Reason::NoSpaceHere => mark("There is not enough free space for it on this computer."),
        Reason::DiskHere => mark("This computer could not read or write the files."),
        Reason::Unusable => mark("This capture cannot be sent to another computer."),
    }
}

impl Away {
    /// In a few words, where a badge or a tile says how far a run got: "On Studio PC · 42%".
    pub fn short(&self) -> String {
        let named = |words: &str| fill(words, &[("computer", &self.computer)]);
        match self.state {
            State::Preparing if self.device.is_empty() => tr("Choosing the fastest computer").into(),
            State::Preparing => named(tr("On {computer} · getting ready")),
            State::Queued => named(tr("On {computer} · next in line")),
            State::Paused if self.held => named(tr("On {computer} · waiting")),
            State::Paused => named(tr("On {computer} · paused")),
            State::Waiting(_) => named(tr("On {computer} · waiting")),
            _ => orbiters_i18n::tr!("On {computer} · {percent}", computer = self.computer, percent = orbiters_ui::format::percent(f64::from(self.fraction), 1.0)),
        }
    }

    /// How far it got, under the computer's name: none while it waits for something.
    pub fn far(&self) -> Option<String> {
        matches!(self.state, State::Sending | State::Running | State::Returning).then(|| orbiters_ui::format::percent(f64::from(self.fraction), 1.0))
    }

    /// What it is doing, as a sentence.
    pub fn sentence(&self) -> String {
        let named = |words: &str| fill(words, &[("computer", &self.computer)]);
        match self.state {
            State::Preparing if self.device.is_empty() => tr("Your computers are being compared.").into(),
            State::Preparing | State::Sending => named(tr("The capture is going to {computer}.")),
            State::Queued => named(tr("{computer} starts it in a moment.")),
            State::Paused if self.held => named(tr("It goes to {computer} once this computer is free.")),
            State::Paused => named(tr("{computer} paused it, and goes on by itself.")),
            State::Returning => named(tr("Its 3D view is coming back from {computer}.")),
            State::Waiting(_) => named(tr("Waiting for {computer} to be reachable again.")),
            _ => named(tr("{computer} is making it: this computer stays free.")),
        }
    }
}

/// The whole way's share: the frames go, it is made, it comes back.
fn fraction(j: &remote::Job) -> f32 {
    let sent = if j.total > 0 { (j.sent as f32 / j.total as f32).clamp(0.0, 1.0) } else { 0.0 };
    match j.state {
        State::Preparing => 0.0,
        State::Returning => 0.97,
        State::Finished => 1.0,
        _ if j.progress == 0 => 0.15 * sent,
        _ => 0.15 + 0.8 * f32::from(j.progress.min(1000)) / 1000.0,
    }
}

fn over(state: State) -> bool {
    matches!(state, State::Local(_) | State::Finished | State::Stopped | State::Failed(_))
}

/// What work of this computer's graphics card may cost a game that runs on it.
pub const NOW_COST: &str = mark("Your game may lose some FPS");

impl Snapshot {
    /// What is known of the other computers: nothing with device sync off.
    fn remote_3d(&self) -> Option<&remote::Snapshot> {
        self.devices.reconstruction.as_ref().filter(|_| self.settings.devices.sync)
    }

    /// The link's comparison for `dir`, of the captures compared so far.
    fn offer(&self, dir: &Path) -> Option<&remote::Offer> {
        self.remote_3d()?.offers.iter().find(|o| same(&o.dir, dir))
    }

    /// Why the 3D view of `dir`, asked for on another computer, could not even set out.
    pub fn refused(&self, dir: &Path) -> Option<Reason> {
        self.remote_3d()?.refusals.iter().find(|r| r.make && same(&r.dir, dir)).map(|r| r.reason)
    }

    /// The name of one of the person's computers.
    pub fn computer_name(&self, id: &str) -> String {
        let name = self.devices.devices.iter().find(|d| d.id == id).map(|d| d.name.trim()).filter(|n| !n.is_empty());
        let Some(name) = name else { return tr("your other computer").into() };
        if name.chars().count() <= NAME_MAX {
            return name.into();
        }
        format!("{}…", name.chars().take(NAME_MAX - 1).collect::<String>().trim_end())
    }

    /// The computers that can take a 3D view now, the fastest first: how long each would need, the way there and back included once measured.
    pub fn helpers(&self, dir: &Path) -> Vec<(String, u32)> {
        let Some(r) = self.remote_3d() else { return Vec::new() };
        let offer = self.offer(dir);
        let mut able: Vec<_> = r
            .computers
            .iter()
            .filter(|c| c.refusal.is_none())
            .map(|c| {
                let measured = offer.and_then(|o| o.choices.iter().find(|e| e.device == c.device)).map(|e| e.seconds);
                (c.device.clone(), measured.unwrap_or_else(|| c.capacity.training_seconds()))
            })
            .collect();
        able.sort_by_key(|(_, seconds)| *seconds);
        able
    }

    /// Whether what goes to another computer waits: this one takes a capture or records a video, which comes first.
    pub fn sends_later(&self) -> bool {
        self.capture.state != crate::state::CaptureState::Idle || self.video_rec.state != crate::state::VideoRecState::Idle || self.remote_3d().is_some_and(|r| r.here.capturing)
    }

    pub(crate) fn playing_here(&self) -> bool {
        self.vrchat.runs_here() || self.remote_3d().is_some_and(|r| r.here.playing)
    }

    /// VRChat runs on this very computer: what uses its graphics card now costs the game FPS.
    pub fn game_here(&self) -> bool {
        self.vrchat.runs_here() || !orbiters_core::osc::VRCHAT_RUNS_HERE && matches!(self.launcher.game, orbiters_core::launcher::Game::Running(_))
    }

    /// The person plays on this computer: VRChat runs here, or they are in VR, in whatever it is. The one answer for all that keeps off the
    /// graphics card and the line meanwhile: what is lent to their other computers, what moves between them, what is prepared for a share.
    /// The workers pace themselves by the same two programs (`orbiters_reconstruct::priority::GAMES`). `on_break`: the headset has been off a
    /// minute (`Controller::headset_on_break`), which ends VR and not a VRChat that still runs.
    pub fn playing(&self, on_break: bool) -> bool {
        self.steamvr.running && !on_break || self.game_here()
    }

    /// Whether a share pressed now says what it may cost the game: its files are made on this computer first, at once.
    pub fn share_costs(&self) -> bool {
        self.playing(false)
    }

    /// Why it could not start here at once, as far as that still holds.
    fn here_after(&self, dir: &Path) -> Option<Reason> {
        let after = self.offer(dir)?.here_after?;
        let holds = match after {
            Reason::Playing => self.playing_here(),
            Reason::Busy => self.sends_later() || self.reconstruction.as_ref().is_some_and(|j| !j.improve) || !self.reconstruct_queue.is_empty(),
            _ => true,
        };
        holds.then_some(after)
    }

    /// Where the 3D view of `dir` is made. `asked`: the person pressed for it, else it starts by itself after a capture. Beside a game nothing
    /// leaves by itself, the card before the eyes asks; pressed, it goes to another computer, which costs the game nothing.
    pub fn where_made(&self, dir: &Path, asked: bool) -> Where {
        let helpers = self.helpers(dir);
        let (Some(r), Some((best, seconds))) = (self.remote_3d(), helpers.first()) else { return Where::Here };
        if self.playing_here() {
            return if asked { Where::On(best.clone()) } else { Where::Here };
        }
        let offer = self.offer(dir);
        // This computer is taken, the other is not.
        if self.here_after(dir).is_some() && !self.sends_later() {
            return Where::On(best.clone());
        }
        let here = offer.map_or_else(|| r.here.local_seconds(), |o| o.here_seconds);
        match clearly_faster(*seconds, here) {
            true if offer.is_some() => Where::On(best.clone()),
            true => Where::Fastest,
            false => Where::Here,
        }
    }

    /// The 3D view of `dir` under way on another computer.
    pub fn away(&self, dir: &Path) -> Option<Away> {
        let j = self.remote_3d()?.jobs.iter().find(|j| !j.incoming && !over(j.state) && same(&j.dir, dir))?;
        Some(Away { computer: self.computer_name(&j.device), device: j.device.clone(), state: j.state, fraction: fraction(j), first: j.first, held: j.progress == 0 && (self.sends_later() || self.playing_here()) })
    }

    /// This computer's captures under way on another.
    pub fn made_away(&self) -> Vec<std::path::PathBuf> {
        self.remote_3d().map(|r| r.jobs.iter().filter(|j| !j.incoming && !over(j.state)).map(|j| j.dir.clone()).collect()).unwrap_or_default()
    }

    /// Whether something of `dir`'s 3D view is under way on another computer or in line here.
    pub fn making(&self, dir: &Path) -> bool {
        self.reconstruction.as_ref().is_some_and(|j| same(&j.session_dir, dir)) || self.reconstruct_queue.iter().any(|d| same(d, dir)) || self.away(dir).is_some()
    }

    /// The run at the top of Photos & captures: this computer's, else one of its captures made on another, else what comes in for another.
    pub fn run_on_show(&self) -> Option<crate::state::ReconstructionJob> {
        if let Some(j) = &self.reconstruction {
            return Some(j.clone());
        }
        let jobs = &self.remote_3d()?.jobs;
        if let Some(j) = jobs.iter().find(|j| !j.incoming && !over(j.state)) {
            return self.run_of(&j.dir);
        }
        let j = jobs.iter().find(|j| j.incoming && !over(j.state))?;
        let mut job = crate::state::ReconstructionJob::new(j.dir.clone(), false);
        job.floor = fraction(j);
        Some(job)
    }

    /// One of the other computers by its key ([`key`]): its id.
    pub fn computer_of(&self, wanted: u64) -> Option<String> {
        self.devices.devices.iter().find(|d| key(&d.id) == wanted).map(|d| d.id.clone())
    }

    /// The run on show for `dir`: this computer's, or another's in the same terms.
    pub fn run_of(&self, dir: &Path) -> Option<crate::state::ReconstructionJob> {
        if let Some(j) = self.reconstruction.as_ref().filter(|j| same(&j.session_dir, dir)) {
            return Some(j.clone());
        }
        let away = self.away(dir)?;
        let mut job = crate::state::ReconstructionJob::new(dir.to_path_buf(), false);
        job.floor = away.fraction;
        job.first = away.first;
        job.paused = matches!(away.state, State::Paused | State::Waiting(_));
        Some(job)
    }

    /// The computer the 3D view at `dir` is made for: only on the computer that helps.
    pub fn lent(&self, dir: &Path) -> Option<String> {
        self.remote_3d()?.jobs.iter().find(|j| j.incoming && j.dir == dir).map(|j| self.computer_name(&j.device))
    }

    /// Why another computer did not make the 3D view of `dir`, and what became of it: while it is made here instead, or once nothing makes it.
    pub fn came_home(&self, dir: &Path) -> Option<String> {
        let Some(j) = self.remote_3d()?.jobs.iter().find(|j| !j.incoming && same(&j.dir, dir)) else {
            let reason = self.refused(dir)?;
            return Some(if self.making(dir) { self.home_again(dir, reason, "") } else { self.not_made(reason, "") });
        };
        match j.state {
            // Under way or in line here: not once that was stopped, failed or was taken off the line.
            State::Local(Some(reason)) if self.making(dir) => Some(self.home_again(dir, reason, &j.device)),
            State::Local(Some(reason)) => Some(self.not_made(reason, &j.device)),
            State::Failed(reason) => Some(self.not_made(reason, &j.device)),
            _ => None,
        }
    }

    /// Why the computer `device` did not make it, and that this one does: at once, or when the game it was to spare is over.
    pub fn home_again(&self, dir: &Path, reason: Reason, device: &str) -> String {
        use crate::state::MakeWhen;
        let started = self.reconstruction.as_ref().is_some_and(|j| same(&j.session_dir, dir) && !j.paused);
        let then = match self.chosen_when(dir).filter(|_| !started) {
            Some(MakeWhen::AfterVr) if self.steamvr.running => tr("It is made here once you leave VR."),
            Some(MakeWhen::AfterGame) if self.playing_here() => tr("It is made here once VRChat is closed."),
            _ => tr("It is made here instead."),
        };
        self.because(reason, device, then)
    }

    fn not_made(&self, reason: Reason, device: &str) -> String {
        self.because(reason, device, tr("Its 3D view was not made: you can start it again."))
    }

    fn because(&self, reason: Reason, device: &str, then: &str) -> String {
        format!("{} {then}", fill(tr(why(reason)), &[("computer", &self.computer_name(device))]))
    }

    /// The one line where a 3D view can be made, and the other ways. None without another computer able to: nothing of it shows.
    pub fn plan(&self, dir: &Path) -> Option<Plan> {
        let helpers = self.helpers(dir);
        let away = self.away(dir);
        let here = Way { device: None, label: tr(HERE).into() };
        let on = |id: &str| Way { device: Some(id.into()), label: orbiters_i18n::tr!("Make it on {computer}", computer = self.computer_name(id)) };
        if let Some(away) = away {
            let mut ways = vec![here];
            ways.extend(helpers.iter().filter(|(id, _)| *id != away.device).map(|(id, _)| on(id)));
            return Some(Plan { line: away.sentence(), ways });
        }
        let (fastest, _) = helpers.first()?;
        if self.making(dir) {
            return Some(Plan { line: self.came_home(dir).unwrap_or_else(|| tr("It is made on this computer.").into()), ways: helpers.iter().map(|(id, _)| on(id)).collect() });
        }
        let measured = self.offer(dir);
        let seconds = |id: &str| measured?.choices.iter().find(|c| c.device == id).map(|c| rough(c.seconds));
        let at_home = measured.map(|o| rough(o.here_seconds));
        let chosen = match self.where_made(dir, true) {
            Where::Here => None,
            Where::Fastest => Some(fastest.clone()),
            Where::On(id) => Some(id),
        };
        // The chosen one first; the best of the others after it.
        let line = match (&chosen, at_home) {
            (Some(id), Some(at_home)) => match seconds(id) {
                Some(there) if !self.sends_later() && self.here_after(dir).is_some() => {
                    let words = match self.here_after(dir) {
                        Some(Reason::Playing) if self.steamvr.running && !self.n4n0.desktop_mode => tr("On {computer} now, about {time} · here when you leave VR"),
                        Some(Reason::Playing) => tr("On {computer} now, about {time} · here once VRChat is closed"),
                        _ => tr("On {computer} now, about {time} · here after the others"),
                    };
                    fill(words, &[("computer", &self.computer_name(id)), ("time", &there)])
                }
                Some(there) => orbiters_i18n::tr!("On {computer}, about {time} · here about {here}", computer = self.computer_name(id), time = there, here = at_home),
                None => orbiters_i18n::tr!("On {computer}", computer = self.computer_name(id)),
            },
            (Some(id), None) => orbiters_i18n::tr!("On {computer}", computer = self.computer_name(id)),
            (None, Some(at_home)) => match seconds(fastest) {
                Some(there) => orbiters_i18n::tr!("Here, about {here} · on {computer} about {time}", computer = self.computer_name(fastest), time = there, here = at_home),
                None => tr("On this computer").into(),
            },
            (None, None) => tr("On this computer").into(),
        };
        let mut ways: Vec<_> = chosen.is_some().then_some(here).into_iter().collect();
        ways.extend(helpers.iter().filter(|(id, _)| Some(id) != chosen.as_ref()).map(|(id, _)| on(id)));
        Some(Plan { line, ways })
    }

    /// Whether another computer could make it, and nothing makes it yet.
    pub fn can_compare(&self, dir: &Path) -> bool {
        !self.helpers(dir).is_empty() && !self.making(dir)
    }

    /// Whether the comparison for `dir` is worth asking for: another computer could make it, and it was not measured for this capture yet.
    /// Beside a game the list of computers stands still, so one switched on or free since is found by asking too.
    pub fn wants_estimate(&self, dir: &Path) -> bool {
        let could = self.can_compare(dir) || self.playing_here() && self.remote_3d().is_some() && !self.making(dir);
        could && self.offer(dir).is_none()
    }

    /// The person's other computers that are there and take none until something is changed on them, each with why.
    pub fn never_take(&self) -> Vec<String> {
        let computers = self.remote_3d().map(|r| r.computers.as_slice()).unwrap_or_default();
        computers.iter().filter_map(|c| c.refusal.filter(|r| matches!(r, Reason::Update | Reason::Off)).map(|r| self.because(r, &c.device, "").trim_end().to_string())).collect()
    }
}

/// Tests and the pictures: two made-up computers beside this one.
pub mod made_up {
    use super::*;
    use crate::devices::Shown;
    use orbiters_device_reconstruct::{Capacity, Class, Computer, Estimate, Job, Offer};

    pub const STUDIO: &str = "studio";
    pub const LAPTOP: &str = "laptop";

    /// Device sync on, a fast and a slower computer that can both take one.
    pub fn with_helpers(s: &mut Snapshot) {
        let mut settings = (*s.settings).clone();
        settings.devices.sync = true;
        s.settings.set(settings);
        s.devices.state = crate::devices::State::Member;
        s.devices.offered = Some(true);
        s.devices.devices = [(STUDIO, "Studio PC", "windows"), (LAPTOP, "Living room Mac", "macos")].map(|(id, name, platform)| Shown { id: id.into(), name: name.into(), platform: platform.into(), ..Default::default() }).to_vec();
        let computer = |id: &str, class| Computer { device: id.into(), capacity: Capacity { class, ..Default::default() }, bytes_per_second: Some(40 << 20), refusal: None };
        s.devices.reconstruction =
            Some(remote::Snapshot { here: Capacity { class: Class::Integrated, ..Default::default() }, computers: vec![computer(LAPTOP, Class::Standard), computer(STUDIO, Class::HighEnd)], ..Default::default() });
    }

    pub fn measured(s: &mut Snapshot, dir: &Path, here: u32, studio: u32) {
        let choice = |id: &str, seconds| Estimate { device: id.into(), transfer_seconds: 6, seconds, reused: false };
        let r = s.devices.reconstruction.as_mut().unwrap();
        r.offers.retain(|o| o.dir != dir);
        r.offers.push(Offer { dir: dir.into(), bytes: 180 << 20, here_after: None, transfer_after: None, here_seconds: here, choices: vec![choice(LAPTOP, 200), choice(STUDIO, studio)], fastest: Some(STUDIO.into()) });
    }

    pub fn job(s: &mut Snapshot, dir: &Path, incoming: bool, state: State, progress: u16) {
        let r = s.devices.reconstruction.as_mut().unwrap();
        r.jobs = vec![Job { dir: dir.into(), device: STUDIO.into(), incoming, state, progress, first: progress > 300, sent: 90, received: 0, total: 180, wait: false }];
    }
}

#[cfg(test)]
mod tests {
    use super::made_up::*;
    use super::*;
    use std::path::PathBuf;

    fn dir() -> PathBuf {
        PathBuf::from("C:/Sessions/Palm Bay")
    }

    fn snap() -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        with_helpers(&mut s);
        s
    }

    /// Off for everyone without device sync, and without a computer that can: made here, no line, whatever an old view still says.
    #[test]
    fn nothing_shows_without_another_computer() {
        let mut s = snap();
        job(&mut s, &dir(), false, State::Running, 400);
        let mut settings = (*s.settings).clone();
        settings.devices.sync = false;
        s.settings.set(settings);
        assert_eq!((s.plan(&dir()), s.away(&dir()), s.where_made(&dir(), true), s.wants_estimate(&dir())), (None, None, Where::Here, false));
        let mut s = snap();
        for c in &mut s.devices.reconstruction.as_mut().unwrap().computers {
            c.refusal = Some(Reason::Playing);
        }
        assert_eq!((s.plan(&dir()), s.where_made(&dir(), true)), (None, Where::Here));
        assert_eq!(Snapshot::new(Default::default()).plan(&dir()), None);
    }

    /// Switched on after the game started: the list says nothing of it yet, and the capture's card is to offer it.
    #[test]
    fn beside_a_game_the_computers_are_looked_at_after_each_capture() {
        let mut s = snap();
        s.devices.reconstruction.as_mut().unwrap().computers.clear();
        assert!(!s.wants_estimate(&dir()), "outside a game the list is kept up to date");
        s.devices.reconstruction.as_mut().unwrap().here.playing = true;
        assert!(s.wants_estimate(&dir()));
        s.reconstruct_queue.set(vec![dir()]);
        assert!(!s.wants_estimate(&dir()), "made already");
    }

    /// Settings say why a computer that is there is never offered; what passes by itself is not said there.
    #[test]
    fn a_computer_with_another_version_says_so() {
        let mut s = snap();
        assert!(s.never_take().is_empty());
        let computers = &mut s.devices.reconstruction.as_mut().unwrap().computers;
        computers[0].refusal = Some(Reason::Playing);
        computers[1].refusal = Some(Reason::Update);
        assert_eq!(s.never_take(), ["Studio PC runs another version of Orbiters - N4N0."]);
    }

    /// By itself on the fastest only when that is clearly faster, saying how long each takes, with the other ways one press away.
    #[test]
    fn it_goes_to_the_fastest_when_that_is_clearly_faster_and_says_so() {
        let mut s = snap();
        assert_eq!(s.where_made(&dir(), false), Where::Fastest, "not measured with this capture yet: the link compares");
        assert_eq!(s.plan(&dir()).unwrap().line, "On Studio PC");
        measured(&mut s, &dir(), 300, 38);
        assert_eq!(s.where_made(&dir(), false), Where::On(STUDIO.into()));
        let plan = s.plan(&dir()).unwrap();
        assert_eq!(plan.line, "On Studio PC, about 40 s · here about 5 min");
        assert_eq!(plan.ways.iter().map(|w| w.label.as_str()).collect::<Vec<_>>(), ["Make it here", "Make it on Living room Mac"]);
        assert!(!s.wants_estimate(&dir()), "asked once");
        measured(&mut s, &dir(), 42, 38);
        assert_eq!(s.where_made(&dir(), true), Where::Here, "four seconds are not worth the way");
        let plan = s.plan(&dir()).unwrap();
        assert_eq!(plan.line, "Here, about 45 s · on Studio PC about 40 s");
        assert_eq!(plan.ways[0].device.as_deref(), Some(STUDIO));
        assert!(s.wants_estimate(&PathBuf::from("C:/Sessions/another")));
    }

    /// Beside a game nothing leaves by itself: the card asks. A press sends it, however fast this computer is: the game keeps the graphics card.
    #[test]
    fn beside_a_game_it_goes_only_when_asked() {
        let mut s = snap();
        measured(&mut s, &dir(), 42, 38);
        s.devices.reconstruction.as_mut().unwrap().here.playing = true;
        assert_eq!(s.where_made(&dir(), false), Where::Here);
        assert_eq!(s.where_made(&dir(), true), Where::On(STUDIO.into()));
    }

    /// Here is held back, by the game or by others in line: the line says from when each could start, and the free computer takes it.
    #[test]
    fn the_line_says_from_when_each_could_start() {
        let mut s = snap();
        measured(&mut s, &dir(), 42, 38);
        s.devices.reconstruction.as_mut().unwrap().offers[0].here_after = Some(Reason::Playing);
        assert_eq!(s.plan(&dir()).unwrap().line, "Here, about 45 s · on Studio PC about 40 s", "the game is closed since");
        s.devices.reconstruction.as_mut().unwrap().here.playing = true;
        assert_eq!(s.plan(&dir()).unwrap().line, "On Studio PC now, about 40 s · here once VRChat is closed");
        s.steamvr.running = true;
        assert_eq!(s.plan(&dir()).unwrap().line, "On Studio PC now, about 40 s · here when you leave VR");
        let r = s.devices.reconstruction.as_mut().unwrap();
        r.here.playing = false;
        r.offers[0].here_after = Some(Reason::Busy);
        s.reconstruct_queue.set(vec![PathBuf::from("C:/Sessions/another")]);
        assert_eq!(s.where_made(&dir(), false), Where::On(STUDIO.into()));
        assert_eq!(s.plan(&dir()).unwrap().line, "On Studio PC now, about 40 s · here after the others");
    }

    /// Asked for during a capture, it says that it goes once that is over.
    #[test]
    fn during_a_capture_it_says_when_it_goes() {
        let mut s = snap();
        job(&mut s, &dir(), false, State::Paused, 0);
        s.devices.reconstruction.as_mut().unwrap().here.capturing = true;
        let away = s.away(&dir()).unwrap();
        assert_eq!((away.short().as_str(), away.sentence().as_str()), ("On Studio PC · waiting", "It goes to Studio PC once this computer is free."));
    }

    /// Each state has its words, where it is made, and its way on.
    #[test]
    fn every_state_says_where_it_is_and_what_can_change_it() {
        for (state, short) in [
            (State::Preparing, "On Studio PC · getting ready"),
            (State::Sending, "On Studio PC · 7.5%"),
            (State::Queued, "On Studio PC · next in line"),
            (State::Paused, "On Studio PC · paused"),
            (State::Waiting(Reason::Offline), "On Studio PC · waiting"),
            (State::Returning, "On Studio PC · 97.0%"),
        ] {
            let mut s = snap();
            job(&mut s, &dir(), false, state, 0);
            let away = s.away(&dir()).unwrap();
            assert_eq!(away.short(), short);
            assert!(away.sentence().contains("Studio PC") && away.sentence().ends_with('.'), "{state:?}");
            let plan = s.plan(&dir()).unwrap();
            assert_eq!((plan.line, plan.ways[0].device.clone()), (away.sentence(), None), "here is one press away");
            assert!(s.making(&dir()) && s.run_of(&dir()).is_some());
        }
        let mut s = snap();
        job(&mut s, &dir(), false, State::Running, 500);
        assert_eq!(s.away(&dir()).unwrap().short(), "On Studio PC · 55.0%");
        assert!(s.run_of(&dir()).unwrap().first, "its first picture opens as one made here does");
        assert!((crate::state::overall_progress(&s.run_of(&dir()).unwrap()) - 0.55).abs() < 1e-6);
    }

    /// What went wrong, in one sentence naming the computer, and that it is made here instead; nothing for a stop of one's own.
    #[test]
    fn a_failure_is_said_with_what_became_of_it() {
        use Reason::*;
        for reason in [Offline, Update, Off, Busy, Playing, Battery, SpaceUnknown, NoSpace, Disk, Invalid, Changed, Stopped, Worker, NoSpaceHere, DiskHere, Unusable] {
            let mut s = snap();
            job(&mut s, &dir(), false, State::Local(Some(reason)), 0);
            s.reconstruct_queue.set(vec![dir()]);
            assert!(s.away(&dir()).is_none());
            let said = s.came_home(&dir()).unwrap();
            assert!(said.ends_with("It is made here instead.") && !said.contains('{'), "{said}");
            // What went wrong on this computer is never said of the other one.
            assert_eq!(said.contains("Studio PC"), ![Changed, NoSpaceHere, DiskHere, Unusable].contains(&reason), "{said}");
            // Its run here was stopped or failed since, or taken off the line.
            s.reconstruct_queue.set(vec![]);
            assert!(s.came_home(&dir()).unwrap().ends_with("you can start it again."), "{reason:?}");
            job(&mut s, &dir(), false, State::Failed(reason), 0);
            assert!(s.came_home(&dir()).unwrap().ends_with("you can start it again."));
        }
        for state in [State::Local(None), State::Stopped, State::Finished, State::Running] {
            let mut s = snap();
            job(&mut s, &dir(), false, state, 0);
            assert_eq!(s.came_home(&dir()), None, "{state:?}");
        }
    }

    /// Chosen elsewhere for the game's sake, it is made here only once that is over, and says when; under way since, it says so.
    #[test]
    fn beside_a_game_it_says_when_it_is_made_here() {
        use crate::state::{MakeWhen, ReconstructionJob};
        let mut s = snap();
        job(&mut s, &dir(), false, State::Local(Some(Reason::Worker)), 0);
        s.reconstruct_queue.set(vec![dir()]);
        s.reconstruct_when.set(vec![(dir(), MakeWhen::AfterVr)]);
        s.steamvr.running = true;
        assert_eq!(s.came_home(&dir()).unwrap(), "Studio PC could not make it. It is made here once you leave VR.");
        assert_eq!(s.plan(&dir()).unwrap().line, s.came_home(&dir()).unwrap());
        s.reconstruction = Some(ReconstructionJob::new(dir(), false));
        assert!(s.came_home(&dir()).unwrap().ends_with("It is made here instead."));
        s.reconstruction = None;
        s.steamvr.running = false;
        s.reconstruct_when.set(vec![(dir(), MakeWhen::AfterGame)]);
        s.devices.reconstruction.as_mut().unwrap().here.playing = true;
        assert_eq!(s.came_home(&dir()).unwrap(), "Studio PC could not make it. It is made here once VRChat is closed.");
    }

    /// Two captures at once: each has its own numbers, and what one was refused for shows on that one alone.
    #[test]
    fn two_captures_never_mix() {
        let other = PathBuf::from("C:/Sessions/Lantern Pier");
        let mut s = snap();
        measured(&mut s, &dir(), 300, 38);
        measured(&mut s, &other, 42, 38);
        assert_eq!(s.plan(&dir()).unwrap().line, "On Studio PC, about 40 s · here about 5 min");
        assert_eq!(s.plan(&other).unwrap().line, "Here, about 45 s · on Studio PC about 40 s");
        let r = s.devices.reconstruction.as_mut().unwrap();
        r.refusals = vec![remote::Refusal { dir: other.clone(), reason: Reason::Changed, make: true }, remote::Refusal { dir: dir(), reason: Reason::Disk, make: false }];
        assert_eq!(s.came_home(&other).unwrap(), "The capture changed meanwhile. Its 3D view was not made: you can start it again.");
        assert_eq!(s.came_home(&dir()), None, "a comparison that failed is no 3D view that did");
    }

    /// The computer that helps knows for whom, and never takes the job for one of its own captures.
    #[test]
    fn the_computer_that_helps_says_for_whom() {
        let mut s = snap();
        job(&mut s, &dir(), true, State::Running, 400);
        assert_eq!(s.lent(&dir()).as_deref(), Some("Studio PC"));
        assert!(s.away(&dir()).is_none() && s.came_home(&dir()).is_none());
    }

    /// A name from another computer is cut, and one no longer known has words.
    #[test]
    fn a_long_name_is_cut() {
        let mut s = snap();
        s.devices.devices[0].name = "The computer in the attic with the long name".into();
        assert_eq!(s.computer_name(STUDIO).chars().count(), NAME_MAX);
        assert_eq!(s.computer_name("gone"), "your other computer");
    }
}
