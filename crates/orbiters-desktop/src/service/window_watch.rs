//! Opening the app always gives a window (batch 1277). Whoever opens it (a second launch, the tray, `--show`, a page asked for from a menu)
//! comes to [`Service::show_window`] or [`Service::show_page`], and from then on one thread sees to it that the window is there
//! ([`Service::see_to_the_window`]): it asks the window whether it is up, and hears where its own thread stands until it is
//! ([`crate::window_up`]). A window that is stuck is ended by its own handle and another one opens on the page it had; one whose process
//! ended before it was up (its graphics card failed, it was closing when it was asked) is followed by another one.
//!
//! What follows is not the same once more (batch 1318, [`Draws`]): the computer's other graphics card, then none at all. It never goes in a
//! circle, and it never ends in nothing: when no way brings a window up, the person is told, and what to do ([`crate::no_window`]).

use super::*;
use crate::gpu::On;
use crate::window_up::{judge, never_links, stood, Stands, Verdict, Why};
use orbiters_core::settings::WindowGpu;

/// What a window draws on: each that does not come up is followed by one that starts in the next way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Draws {
    /// What the settings choose.
    #[default]
    AsChosen,
    /// The graphics card they do not (the same one again, where there is no other), its device made in another order.
    OtherCard,
    /// No graphics card: Windows' own drawing, slower. It says so ([`crate::app`]).
    Software,
}

impl Draws {
    const WAYS: [Draws; 3] = [Draws::AsChosen, Draws::OtherCard, Draws::Software];

    /// The first way not among `tried`.
    fn after(tried: &[Draws]) -> Option<Draws> {
        Self::WAYS.into_iter().find(|way| !tried.contains(way))
    }

    pub(super) fn on(self, chosen: WindowGpu) -> On {
        match (self, chosen) {
            (Draws::Software, _) => On::Software,
            (Draws::OtherCard, WindowGpu::IntegratedGpu) => On::Gpu(WindowGpu::GraphicsCard),
            (Draws::OtherCard, WindowGpu::GraphicsCard) => On::Gpu(WindowGpu::IntegratedGpu),
            (Draws::AsChosen, chosen) => On::Gpu(chosen),
        }
    }

    fn said(self) -> &'static str {
        match self {
            Draws::AsChosen => "as the settings choose",   // i18n: not shown (the log)
            Draws::OtherCard => "on the other graphics card", // i18n: not shown (the log)
            Draws::Software => "without a graphics card",  // i18n: not shown (the log)
        }
    }
}

/// The way that brought a window up after others had not is the first for this long: each of the others may take most of a minute. Not for
/// good: what held the graphics card may be over.
const KEPT: Duration = Duration::from_secs(3600);
/// Between two starts of one opening that both end at once.
const APART: Duration = Duration::from_millis(300);
const LOOK: Duration = Duration::from_millis(100);
/// Between two looks, this long says that nothing of the computer ran.
const NOTHING_RAN: Duration = Duration::from_secs(5);
/// A window that is ended has this long to say where its own thread stands.
const SAYS_WITHIN: Duration = Duration::from_secs(2);
/// A window that took this long to be up is said in the log.
const WORTH_SAYING: Duration = Duration::from_secs(3);

/// The way of a window that took so long to come up, those before it included, is worth keeping ([`KEPT`]).
const WORTH_KEEPING: Duration = Duration::from_secs(10);

/// For how long a window's process that does not answer has done nothing, seen from here.
#[derive(Default)]
struct Quiet {
    #[cfg(windows)]
    idle: orbiters_ui::at_work::Idle,
    last: Duration,
}

impl Quiet {
    fn of(&mut self, pid: u32) -> Duration {
        #[cfg(windows)]
        {
            self.last = self.idle.of(pid, None);
        }
        #[cfg(not(windows))]
        let _ = pid;
        self.last
    }

    fn last(&self) -> u64 {
        self.last.as_millis() as u64
    }
}

/// How many threads the process `pid` has, and how many of them somebody holds: one that answers nothing may have been stopped from outside.
fn threads_of(pid: u32) -> (u32, u32) {
    #[cfg(windows)]
    return orbiters_ui::at_work::Work::of(pid, None).map_or((0, 0), |w| w.threads());
    #[cfg(not(windows))]
    {
        let _ = pid;
        (0, 0)
    }
}

/// What is known of the window asked for.
#[derive(Default)]
pub(super) struct Asked {
    /// How often the window was asked for so far.
    times: u64,
    /// The thread that sees to it runs.
    seen_to: bool,
    /// The page asked for since the window was last up: a window that replaces the one asked opens on it.
    page: Option<String>,
    /// The link that answered last, when, and what.
    said: Option<(u64, Instant, Stands)>,
    /// How the last window started draws.
    draws: Draws,
    /// The way that worked when others had not, what the settings chose then, and when.
    works: Option<(Draws, WindowGpu, Instant)>,
    /// Windows did not let the window's program run.
    blocked: bool,
}

/// The window's process, for the log: whether it ever linked, how old it is, and how it ended if it did (60195, 60252: windows that ended or
/// fell silent before they were up, and no line said more).
#[derive(Clone, Copy, Debug)]
struct Process {
    linked: bool,
    /// Since it was started, and its exit code once it ended; none when it is not one this service started.
    ours: Option<(Duration, Option<std::process::ExitStatus>)>,
}

impl std::fmt::Display for Process {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.linked { "linked" } else { "never linked" })?; // i18n: not shown (the log)
        match self.ours {
            None => f.write_str(", not started here"), // i18n: not shown (the log)
            Some((age, None)) => write!(f, ", started {} ms ago, still there", age.as_millis()), // i18n: not shown (the log)
            Some((age, Some(code))) => write!(f, ", started {} ms ago, ended ({code})", age.as_millis()), // i18n: not shown (the log)
        }
    }
}

impl orbiters_core::app_log::Plain for Process {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// How a look at the window ended.
#[derive(Debug, PartialEq)]
enum Look {
    Wait,
    /// Up, or closed by the person: nothing more to do.
    Done,
    /// No window is there any more (it ended by itself).
    Gone,
    Stuck { link: Option<u64>, pid: u32, why: Why },
}

impl Service {
    /// What the window of `link` says of itself.
    pub(super) fn window_stands(&self, link: u64, stands: Stands) {
        self.asked.locked().said = Some((link, Instant::now(), stands));
    }

    /// The window was asked for (on `page`): a thread sees to it that it comes up.
    pub(super) fn see_to_the_window(&self, page: Option<String>) {
        {
            let mut asked = self.asked.locked();
            asked.times += 1;
            if page.is_some() {
                asked.page = page;
            }
            if std::mem::replace(&mut asked.seen_to, true) {
                return;
            }
        }
        let Some(svc) = self.me.upgrade() else { return };
        let seeing = move || loop {
            let times = svc.asked.locked().times;
            svc.see_until_up();
            let mut asked = svc.asked.locked();
            // Asked for again meanwhile: the window that is up may be the one closed since.
            if asked.times == times || svc.quitting.load(Ordering::Relaxed) {
                (asked.seen_to, asked.page, asked.said) = (false, None, None);
                return;
            }
        };
        if std::thread::Builder::new().name("window-asked".into()).spawn(seeing).is_err() {
            self.asked.locked().seen_to = false;
        }
    }

    fn see_until_up(self: &Arc<Self>) {
        let mut begun = Instant::now();
        // The link asked, and when: a window that links while this looks is asked then.
        let mut asked: Option<(u64, Instant)> = None;
        // The ways a window did not come up in, and whether one that had been up went wrong: that says nothing of its way.
        let (mut tried, mut went_wrong) = (Vec::new(), false);
        let mut sign = crate::no_window::Sign::default();
        let mut idle = Quiet::default();
        let mut looked = Instant::now();
        while !self.quitting.load(Ordering::Relaxed) {
            // The computer slept, or nothing ran for a while: what the window did not do meanwhile says nothing of it.
            if std::mem::replace(&mut looked, Instant::now()).elapsed() > NOTHING_RAN {
                asked = None;
                idle = Quiet::default();
            }
            let look = self.look_at_the_window(&mut asked, &mut idle);
            // (looked at before anything of it is ended here)
            let process = matches!(look, Look::Gone | Look::Stuck { .. }).then(|| self.window_process(asked.is_some()));
            let process = process.unwrap_or(Process { linked: false, ours: None });
            let (threads, held) = match look {
                Look::Stuck { pid, .. } => threads_of(pid),
                _ => (0, 0),
            };
            let (why, pid, drew) = match look {
                Look::Wait => {
                    sign.follow(begun.elapsed(), || self.is_seen());
                    std::thread::sleep(LOOK);
                    continue;
                }
                Look::Done => {
                    let took = begun.elapsed();
                    if took >= WORTH_SAYING {
                        log_info!("the window was up {ms} ms after it was asked for", ms = took.as_millis() as u64); // i18n: not shown (the log)
                    }
                    if !tried.is_empty() {
                        let chosen = self.ctl.view().settings.window_gpu;
                        let mut now = self.asked.locked();
                        log_warn!("the window came up {how}, {n} before it had not", how = Word(now.draws.said()), n = tried.len()); // i18n: not shown (the log)
                        if took >= WORTH_KEEPING {
                            now.works = Some((now.draws, chosen, Instant::now()));
                        }
                    }
                    return;
                }
                Look::Gone => (None, 0, false),
                Look::Stuck { link, pid, why } => {
                    self.asked_where_it_stands(link, why);
                    let said = self.asked.locked().said.take().filter(|s| Some(s.0) == link).map(|s| s.2);
                    let (place, stage, waits, turns, still, frozen) = stood(said.as_ref());
                    log_warn!(
                        "the window asked for did not come up: {why}; its own thread is {place}, after {stage} (waits {waits}, turns {turns}, still for {still} ms, not run for {frozen} ms, nothing of its process ran for {idle} ms, {held} of its {threads} threads held from outside); its process {process}; it stood at {calls}; it is ended", // i18n: not shown (the log)
                        why = Word(why.said()), place = place, stage = stage, waits = waits, turns = turns, still = still, frozen = frozen,
                        idle = said.as_ref().map_or(idle.last(), |s| s.idle_ms), held = held, threads = threads, process = process, calls = said.as_ref().and_then(|s| s.calls.clone()).unwrap_or_default()
                    );
                    let drew = said.as_ref().map_or(link.is_some(), |s| s.drew);
                    if let Some(page) = said.and_then(|s| s.page) {
                        crate::window_rest::resume::save(&page);
                    }
                    (Some(why), pid, drew)
                }
            };
            // One that was up, or that was closing when it was asked: its way is as good as it was.
            let was_up = drew && !matches!(why, Some(Why::NotShown | Why::NoSurface)) || self.was_closing(why);
            if let Some(link) = asked.take().map(|a| a.0) {
                self.forget_window(link);
            }
            if pid != 0 {
                crate::children::end(pid);
            }
            self.forget_the_process(pid);
            idle = Quiet::default();
            let draws = self.asked.locked().draws;
            let next = if was_up && !std::mem::replace(&mut went_wrong, true) {
                Some(draws)
            } else {
                tried.push(draws);
                Draws::after(&tried)
            };
            if why.is_none() {
                log_info!("the window asked for had ended before it was up (its process {process}): another one opens", process = process); // i18n: not shown (the log)
                std::thread::sleep(APART);
            }
            let next = match next {
                Some(next) => next,
                None => {
                    log_warn!("no window came up in any way (the last one's process {process}): the person is told", process = process); // i18n: not shown (the log)
                    drop(std::mem::take(&mut sign));
                    let (times, blocked) = {
                        let asked = self.asked.locked();
                        (asked.times, asked.blocked)
                    };
                    let case = if blocked { crate::no_window::Case::Blocked } else { crate::no_window::Case::Window };
                    if !crate::no_window::ask(&case, || self.asked.locked().times != times, || self.quitting.load(Ordering::Relaxed)) {
                        return;
                    }
                    log_info!("the window is tried again"); // i18n: not shown (the log)
                    (begun, went_wrong) = (Instant::now(), false);
                    tried.clear();
                    Draws::AsChosen
                }
            };
            if let Some(page) = self.asked.locked().page.clone() {
                *self.page_for_window.locked() = Some(page);
            }
            self.start_window_if_none(Some(next));
        }
    }

    /// The person sees a window of the app's that has drawn.
    fn is_seen(&self) -> bool {
        let link = self.links.locked().iter().find(|l| l.role == Role::Window).map(|l| (l.id, l.pid));
        let drew = |id| self.asked.locked().said.as_ref().is_some_and(|(link, _, s)| *link == id && s.drew);
        #[cfg(windows)]
        return link.is_some_and(|(id, pid)| drew(id) && orbiters_ui::first_window::is_shown(Some(pid), None));
        #[cfg(not(windows))]
        link.is_some_and(|(id, _)| drew(id))
    }

    /// The window's process `pid`, ended here (0: ended by itself), is nobody's window any more, though it may be there for a while: a
    /// graphics driver takes seconds to let go of one, and the next window did not start as long as it did.
    fn forget_the_process(&self, pid: u32) {
        let mut window = self.window.locked();
        if window.as_mut().is_some_and(|(child, _)| child.id() == pid || crate::children::over(child)) {
            *window = None;
        }
    }

    /// The window of `link` is ended now: until then it has a moment to say where its thread stands, if it stands still and its link is heard.
    fn asked_where_it_stands(&self, link: Option<u64>, why: Why) {
        if !matches!(why, Why::Start | Why::Frozen | Why::Busy) {
            return;
        }
        let Some(mailbox) = self.links.locked().iter().find(|l| Some(l.id) == link).map(|l| l.mailbox.clone()) else { return };
        mailbox.post(ToClient::GivenUp);
        let until = Instant::now() + SAYS_WITHIN;
        while Instant::now() < until && self.asked.locked().said.as_ref().is_some_and(|s| Some(s.0) == link && s.2.calls.is_none()) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The window's process as it is now; `linked`: one that was asked, so that had linked.
    fn window_process(&self, linked: bool) -> Process {
        let mut window = self.window.locked();
        Process { linked, ours: window.as_mut().map(|(child, started)| (started.elapsed(), child.try_wait().ok().flatten())) }
    }

    /// The window that ended had been closing when it was asked for: nothing is wrong with its graphics card.
    fn was_closing(&self, why: Option<Why>) -> bool {
        why.is_none() && self.asked.locked().said.take().is_some_and(|(_, _, s)| s.drew || s.leaving.is_some())
    }

    fn look_at_the_window(&self, asked: &mut Option<(u64, Instant)>, quiet: &mut Quiet) -> Look {
        // One that ended closed (or failed) since it was asked for: another one opens at once, and nobody waits for its answer.
        if let Some(code) = self.forget_ended_windows() {
            if self.closed_by_the_person(*asked) {
                return Look::Done;
            }
            if code == 0 {
                let of = asked.map_or(0, |a| a.0);
                self.asked.locked().said.get_or_insert_with(|| (of, Instant::now(), Stands::default())).2.leaving.get_or_insert(true);
            }
            return Look::Gone;
        }
        let linked = self.links.locked().iter().find(|l| l.role == Role::Window).map(|l| (l.id, l.pid, l.mailbox.clone()));
        let Some((link, pid, mailbox)) = linked else {
            if asked.is_some() {
                return if self.closed_by_the_person(*asked) { Look::Done } else { Look::Gone };
            }
            let mut window = self.window.locked();
            if let Some((child, started)) = window.as_mut() {
                if !crate::children::over(child) {
                    let age = started.elapsed();
                    return match never_links(age, if age > NOTHING_RAN { quiet.of(child.id()) } else { Duration::ZERO }) {
                        true => Look::Stuck { link: None, pid: child.id(), why: Why::Silent },
                        false => Look::Wait,
                    };
                }
            }
            drop(window);
            // (it may have linked between the two looks)
            return if self.linked(Role::Window) > 0 { Look::Wait } else { Look::Gone };
        };
        let at = match asked {
            Some((asked, at)) if *asked == link => *at,
            // One it had been asked went, and this one came: closed and opened again, or opened anew by itself.
            _ => {
                mailbox.post(ToClient::AreYouUp);
                *asked = Some((link, Instant::now()));
                return Look::Wait;
            }
        };
        let said = self.asked.locked();
        let said = said.said.as_ref().filter(|s| s.0 == link);
        let heard = said.map_or(at, |s| s.1.max(at)).elapsed();
        // (It does not answer: what it does is seen from here.)
        if heard > NOTHING_RAN {
            quiet.of(pid);
        }
        match judge(at.elapsed(), heard, said.map(|s| &s.2)) {
            Verdict::Up | Verdict::Closed => Look::Done,
            Verdict::Wait => Look::Wait,
            Verdict::End(why) => Look::Stuck { link: Some(link), pid, why },
        }
    }

    /// The window `asked` last said that the person closed it since it was asked for.
    fn closed_by_the_person(&self, asked: Option<(u64, Instant)>) -> bool {
        let said = self.asked.locked();
        said.said.as_ref().is_some_and(|(link, _, s)| Some(*link) == asked.map(|a| a.0) && (s.leaving == Some(false) || s.up))
    }

    /// A window whose process ended is none any more, though its link is there: Windows closes that only once the graphics driver has let go
    /// of the process (60607: closed and opened again, the app asked it for 20 s, and nobody was there to answer). With what it ended.
    pub(super) fn forget_ended_windows(&self) -> Option<i32> {
        let windows: Vec<(u64, u32)> = self.links.locked().iter().filter(|l| l.role == Role::Window).map(|l| (l.id, l.pid)).collect();
        let mut ended = None;
        for (link, pid) in windows {
            if let Some(code) = crate::children::ended_with(pid) {
                self.forget_window(link);
                ended = Some(code);
            }
        }
        ended
    }

    /// The window of `link` is no window of the app any more, whatever becomes of its process.
    pub(super) fn forget_window(&self, link: u64) {
        let mut links = self.links.locked();
        if let Some(i) = links.iter().position(|l| l.id == link) {
            links.remove(i).mailbox.close();
        }
    }

    /// A window's process, unless one runs or starts; one that has ended, or was ended, is none, whether Windows let go of it yet or not.
    /// It draws as `draws` says, else in the way that worked lately ([`KEPT`]), else as the settings choose.
    pub(super) fn start_window_if_none(&self, draws: Option<Draws>) {
        self.forget_ended_windows();
        let mut window = self.window.locked();
        if self.linked(Role::Window) > 0 || window.as_mut().is_some_and(|(child, _)| !crate::children::over(child)) {
            return;
        }
        let snap = self.ctl.view();
        let known = || self.asked.locked().works.filter(|(_, chosen, at)| *chosen == snap.settings.window_gpu && at.elapsed() < KEPT).map(|(way, ..)| way);
        let draws = draws.or_else(known).unwrap_or_default();
        let started = start_window(&self.exe, &self.endpoint, &snap.settings, draws);
        {
            let mut asked = self.asked.locked();
            asked.draws = draws;
            asked.blocked = started.as_ref().is_err_and(crate::children::blocked_by_windows);
        }
        if let Ok(child) = started {
            *window = Some((child, Instant::now()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 60195, 60250, 60389: two windows did not come up, and then there was nothing, though a third way was left.
    #[test]
    fn each_window_that_did_not_come_up_is_followed_by_one_that_starts_differently() {
        let mut tried = Vec::new();
        let mut on = Vec::new();
        while let Some(way) = Draws::after(&tried) {
            on.push(way.on(WindowGpu::IntegratedGpu));
            tried.push(way);
        }
        assert_eq!(on, [On::Gpu(WindowGpu::IntegratedGpu), On::Gpu(WindowGpu::GraphicsCard), On::Software]);
        assert_eq!(Draws::OtherCard.on(WindowGpu::GraphicsCard), On::Gpu(WindowGpu::IntegratedGpu));
        // One that had worked lately and does not now is not the end of it.
        assert_eq!(Draws::after(&[Draws::Software]), Some(Draws::AsChosen));
    }

    /// 60607: the window had closed, and its graphics driver had yet to let go of it: its link was there, and it was asked for 20 s whether it
    /// was up. Opened again, the app has another one at once, and as the settings choose: nothing was wrong with its graphics card.
    #[cfg(windows)]
    #[test]
    fn a_window_that_ended_is_none_though_windows_still_holds_it() {
        use crate::children::{start, tests::HeldAtItsEnd, Tie};
        let service = crate::service::tests::service();
        for (code, closed) in [(0, true), (1, false)] {
            let mut held = HeldAtItsEnd::new(code, |cmd| start(cmd, "test", Tie::Own).unwrap());
            assert!(matches!(held.child.try_wait(), Ok(None)), "it is not gone");
            let list = || service.links.locked().push(Link { id: 900, role: Role::Window, pid: held.child.id(), mailbox: Mailbox::new(true), writes: Default::default() });
            list();
            let mut asked = None;
            assert_eq!(service.look_at_the_window(&mut asked, &mut Quiet::default()), Look::Gone);
            assert_eq!((service.linked(Role::Window), service.was_closing(None)), (0, closed));
            // The person opens the app: it is not asked to come to the front.
            list();
            assert_eq!((service.forget_ended_windows(), service.linked(Role::Window)), (Some(code as i32), 0));
        }
        // One that runs stays.
        let window = crate::ipc::Client::connect(&service.endpoint, Role::Window).unwrap();
        assert!(crate::service::tests::until(|| service.linked(Role::Window) == 1));
        assert_eq!((service.forget_ended_windows(), service.linked(Role::Window)), (None, 1));
        drop(window);
    }

    /// A window that answers nothing: whether somebody stopped it is in the log.
    #[cfg(windows)]
    #[test]
    fn a_process_that_was_stopped_from_outside_is_told() {
        use std::os::windows::process::CommandExt;
        const SUSPENDED: u32 = 0x4;
        let mut child = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).creation_flags(0x0800_0000 | SUSPENDED).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert_eq!(threads_of(child.id()), (1, 1));
        child.kill().unwrap();
        let _ = child.wait();
        let (all, held) = threads_of(std::process::id());
        assert!(all >= 1 && held == 0);
    }
}
