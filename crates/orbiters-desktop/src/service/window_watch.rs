//! Opening the app always gives a window (batch 1277). Whoever opens it (a second launch, the tray, `--show`, a page asked for from a menu)
//! comes to [`Service::show_window`] or [`Service::show_page`], and from then on one thread sees to it that the window is there
//! ([`Service::see_to_the_window`]): it asks the window whether it is up, and hears where its own thread stands until it is
//! ([`crate::window_up`]). A window that is stuck is ended by its own handle and another one opens on the page it had; one whose process
//! ended before it was up (its graphics card failed, it was closing when it was asked) is followed by another one. Once for each time the
//! window is asked for, never in a circle: a computer where the second one does not come up either is left alone, and the log says why.

use super::*;
use crate::window_up::{judge, stood, Stands, Verdict, Why};

/// A window's process that has not linked after this long is not going to.
const LINKS_WITHIN: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_millis(100);
/// Between two looks, this long says that nothing of the computer ran.
const NOTHING_RAN: Duration = Duration::from_secs(5);
/// A window that is ended has this long to say where its own thread stands.
const SAYS_WITHIN: Duration = Duration::from_secs(2);
/// A window that took this long to be up is said in the log.
const WORTH_SAYING: Duration = Duration::from_secs(3);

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
        let begun = Instant::now();
        // The link asked, and when: a window that links while this looks is asked then.
        let mut asked: Option<(u64, Instant)> = None;
        let mut replaced = false;
        let mut looked = Instant::now();
        while !self.quitting.load(Ordering::Relaxed) {
            // The computer slept, or nothing ran for a while: what the window did not do meanwhile says nothing of it.
            if std::mem::replace(&mut looked, Instant::now()).elapsed() > NOTHING_RAN {
                asked = None;
            }
            let look = self.look_at_the_window(&mut asked);
            // (looked at before anything of it is ended here)
            let process = matches!(look, Look::Gone | Look::Stuck { .. }).then(|| self.window_process(asked.is_some()));
            let process = process.unwrap_or(Process { linked: false, ours: None });
            let (why, pid) = match look {
                Look::Wait => {
                    std::thread::sleep(LOOK);
                    continue;
                }
                Look::Done => {
                    let took = begun.elapsed();
                    if took >= WORTH_SAYING {
                        log_info!("the window was up {ms} ms after it was asked for", ms = took.as_millis() as u64); // i18n: not shown (the log)
                    }
                    return;
                }
                Look::Gone => (None, 0),
                Look::Stuck { link, pid, why } => {
                    self.asked_where_it_stands(link, why);
                    let said = self.asked.locked().said.take().filter(|s| Some(s.0) == link).map(|s| s.2);
                    let (place, stage, waits, turns, still, frozen) = stood(said.as_ref());
                    log_warn!(
                        "the window asked for did not come up: {why}; its own thread is {place}, after {stage} (waits {waits}, turns {turns}, still for {still} ms, not run for {frozen} ms); its process {process}; it stood at {calls}; it is ended", // i18n: not shown (the log)
                        why = Word(why.said()), place = place, stage = stage, waits = waits, turns = turns, still = still, frozen = frozen,
                        process = process, calls = said.as_ref().and_then(|s| s.calls.clone()).unwrap_or_default()
                    );
                    if let Some(page) = said.and_then(|s| s.page) {
                        crate::window_rest::resume::save(&page);
                    }
                    (Some(why), pid)
                }
            };
            if let Some(link) = asked.take().map(|a| a.0) {
                self.forget_window(link);
            }
            if pid != 0 {
                crate::children::end(pid);
            }
            if std::mem::replace(&mut replaced, true) {
                log_warn!("a second window did not come up either (its process {process}): it is left at that until the app is opened again", process = process); // i18n: not shown (the log)
                return;
            }
            // Drawing is what failed, or nothing says otherwise: the next one draws on the computer's other graphics card, if it has one.
            let other = matches!(why, None | Some(Why::Start | Why::NoSurface | Why::NotShown)) && !self.was_closing(why);
            if why.is_none() {
                log_info!("the window asked for had ended before it was up (its process {process}): another one opens", process = process); // i18n: not shown (the log)
            }
            if let Some(page) = self.asked.locked().page.clone() {
                *self.page_for_window.locked() = Some(page);
            }
            self.start_window_if_none(other);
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

    fn look_at_the_window(&self, asked: &mut Option<(u64, Instant)>) -> Look {
        let linked = self.links.locked().iter().find(|l| l.role == Role::Window).map(|l| (l.id, l.pid, l.mailbox.clone()));
        let Some((link, pid, mailbox)) = linked else {
            if asked.is_some() {
                return if self.closed_by_the_person(*asked) { Look::Done } else { Look::Gone };
            }
            let mut window = self.window.locked();
            if let Some((child, started)) = window.as_mut() {
                if matches!(child.try_wait(), Ok(None)) {
                    return match started.elapsed() >= LINKS_WITHIN {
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

    /// The window of `link` is no window of the app any more, whatever becomes of its process.
    pub(super) fn forget_window(&self, link: u64) {
        let mut links = self.links.locked();
        if let Some(i) = links.iter().position(|l| l.id == link) {
            links.remove(i).mailbox.close();
        }
    }

    /// A window's process, unless one runs or starts. `other_gpu`: on the graphics card the settings do not choose.
    pub(super) fn start_window_if_none(&self, other_gpu: bool) {
        let mut window = self.window.locked();
        if self.linked(Role::Window) > 0 || window.as_mut().is_some_and(|(child, _)| matches!(child.try_wait(), Ok(None))) {
            return;
        }
        let snap = self.ctl.view();
        let child = if other_gpu {
            use orbiters_core::settings::WindowGpu;
            let mut settings = (*snap.settings).clone();
            settings.window_gpu = match settings.window_gpu {
                WindowGpu::IntegratedGpu => WindowGpu::GraphicsCard,
                WindowGpu::GraphicsCard => WindowGpu::IntegratedGpu,
            };
            start_window(&self.exe, &self.endpoint, &settings)
        } else {
            start_window(&self.exe, &self.endpoint, &snap.settings)
        };
        if let Some(child) = child {
            *window = Some((child, Instant::now()));
        }
    }
}
