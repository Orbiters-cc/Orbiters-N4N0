//! "Restart N4N0" (batch 1203 B): the whole app (the tray service, the window, the overlay and the panels around VRChat's
//! menus) quits as its own Quit does, and starts again on the page the window showed.
//!
//! The service starts a small program first, this same program with `--relaunch-after`, outside the service's job (it
//! outlives the app), then quits. That program waits until no instance of the app runs any more (`single::running`: what
//! a new start needs to be the first one), then starts the app again (`--hidden` when no window was open) with the page to
//! open, and ends. An app that does not finish quitting within [`PATIENCE`] is never started a second time beside it.

use std::path::Path;
use std::time::{Duration, Instant};

/// The argument that starts the relauncher.
pub const ARGUMENT: &str = "--relaunch-after";
/// The service's argument naming the window's page to open once it runs.
pub const PAGE_ARGUMENT: &str = "--page";
/// How long the relauncher waits for the app to have quit: longer than a Quit that hangs is given (`service::quit_limit`).
pub const PATIENCE: Duration = Duration::from_secs(150);
/// Once nothing runs any more: a moment for the last child processes to let their files and SteamVR go.
const SETTLE: Duration = Duration::from_millis(800);

/// What the app starts again with.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Relaunch {
    /// In the tray, without its window (none was open).
    pub hidden: bool,
    /// The window's page to show (the name `App::go_named` reads), when it was open.
    pub page: Option<String>,
}

impl Relaunch {
    /// The relauncher's arguments (after the program).
    pub fn relauncher_args(&self) -> Vec<String> {
        let mut args = vec![ARGUMENT.to_string()];
        args.extend(self.app_args());
        args
    }

    /// The app's own arguments, as the relauncher starts it.
    pub fn app_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if self.hidden {
            args.push("--hidden".to_string());
        } else if let Some(page) = self.page.as_deref().filter(|p| valid_page(p)) {
            args.push(PAGE_ARGUMENT.to_string());
            args.push(page.to_string());
        }
        args
    }

    /// Reads what [`Relaunch::app_args`] wrote (the relauncher's arguments after [`ARGUMENT`], or the service's own).
    pub fn parse(args: &[String]) -> Self {
        let hidden = args.iter().any(|a| a == "--hidden");
        let page = args.iter().position(|a| a == PAGE_ARGUMENT).and_then(|i| args.get(i + 1)).filter(|p| valid_page(p)).cloned();
        Self { hidden, page: if hidden { None } else { page } }
    }
}

/// A page name is a short word of letters: nothing else is ever put on a command line.
fn valid_page(page: &str) -> bool {
    !page.is_empty() && page.len() <= 32 && page.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Waits until `running` says no instance runs, looking every `step` (`sleep` does the waiting), for `patience` at most.
/// True when it no longer runs.
pub fn wait_until_gone(running: impl Fn() -> bool, patience: Duration, step: Duration, mut sleep: impl FnMut(Duration), now: impl Fn() -> Instant) -> bool {
    let until = now() + patience;
    loop {
        if !running() {
            return true;
        }
        if now() >= until {
            return false;
        }
        sleep(step);
    }
}

/// The relauncher: `--relaunch-after [--hidden | --page <name>]`.
pub fn run(args: &[String]) -> anyhow::Result<()> {
    let plan = Relaunch::parse(args);
    let exe = std::env::current_exe()?;
    if !wait_until_gone(crate::single::running, PATIENCE, Duration::from_millis(200), std::thread::sleep, Instant::now) {
        anyhow::bail!("the app had not quit after {PATIENCE:?}: it is not started again beside it"); // i18n: not shown (a log line)
    }
    std::thread::sleep(SETTLE);
    start_detached(&exe, &plan.app_args())?;
    Ok(())
}

/// Starts `program` with `args`, on its own: not in the service's job (a job's end would end it too), no console.
pub fn start_detached(program: &Path, args: &[String]) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB: out of a job that allows it (the service's own children are tied
        // to theirs by handle, `children::Tie::Job`, which this one is not).
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        // (one nobody starts again: an antivirus that has the program's file for a moment is waited for)
        orbiters_update::starts::when_free(orbiters_update::starts::FREE_WITHIN, || true, || match cmd.creation_flags(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).spawn() {
            // A job that refuses breakaway: started inside it, as the update's setup is.
            Err(e) if e.raw_os_error() == Some(5) => cmd.creation_flags(CREATE_NO_WINDOW).spawn(),
            started => started,
        })
        .0
        .map(drop)
    }
    #[cfg(not(windows))]
    cmd.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// The page the window showed comes back; with no window open the app comes back in the tray, as it was.
    #[test]
    fn the_app_comes_back_as_it_was() {
        let shown = Relaunch { hidden: false, page: Some("Projects".into()) };
        assert_eq!(shown.relauncher_args(), strings(&["--relaunch-after", "--page", "Projects"]));
        assert_eq!(Relaunch::parse(&shown.app_args()), shown);
        let tray = Relaunch { hidden: true, page: None };
        assert_eq!(tray.relauncher_args(), strings(&["--relaunch-after", "--hidden"]));
        assert_eq!(Relaunch::parse(&tray.app_args()), tray);
        assert_eq!(Relaunch { hidden: true, page: Some("Home".into()) }.app_args(), strings(&["--hidden"]), "hidden: no page");
        assert_eq!(Relaunch::default().app_args(), Vec::<String>::new(), "no page: the window opens as usual");
    }

    /// Only a plain page name ever reaches a command line.
    #[test]
    fn only_a_plain_page_name_is_passed() {
        for bad in ["", "Home --quit", "../x", "page:Home", "a\"b", &"x".repeat(40)] {
            assert_eq!(Relaunch { hidden: false, page: Some(bad.to_string()) }.app_args(), Vec::<String>::new(), "{bad:?}");
            assert_eq!(Relaunch::parse(&strings(&["--page", bad])).page, None, "{bad:?}");
        }
        assert_eq!(Relaunch::parse(&strings(&["--page"])).page, None, "no value");
    }

    /// The app starts again only once the one that quit is gone, never beside one that hangs.
    #[test]
    fn it_waits_for_the_app_to_be_gone_and_never_starts_a_second() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let looks = Cell::new(0);
        let gone_after_three = || {
            looks.set(looks.get() + 1);
            looks.get() <= 3
        };
        let step = Duration::from_millis(200);
        assert!(wait_until_gone(gone_after_three, PATIENCE, step, |d| clock.set(clock.get() + d), || clock.get()));
        assert_eq!(looks.get(), 4);
        clock.set(start);
        assert!(!wait_until_gone(|| true, PATIENCE, step, |d| clock.set(clock.get() + d), || clock.get()), "still running: no start");
        assert!(clock.get() - start >= PATIENCE && clock.get() - start < PATIENCE + step * 2);
        assert!(wait_until_gone(|| false, PATIENCE, step, |_| panic!("no wait when nothing runs"), Instant::now));
    }
}
