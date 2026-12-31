//! Where the time of a slow Quit went, in one line of the log: a normal one takes half a second, some 3 to 12 s (10WH), and a
//! person waits for it at each update. Its steps are marked as they end; the programs of the app are followed beside them
//! ([`crate::children::follow`]), since most leave while the service is still at its own steps.

use orbiters_core::app_log::Took;
use orbiters_core::locks::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A Quit that took this long is said.
const SLOW: Duration = Duration::from_secs(2);
/// A step shorter than this is left out of the line: what it says is what took the time.
const WORTH_SAYING: Duration = Duration::from_millis(50);

struct Quit {
    begun: Instant,
    /// When the step before ended.
    last: Instant,
    steps: Vec<(&'static str, &'static str, Duration)>,
}

/// The Quit under way; none in a test's teardown of a controller alone.
static QUIT: Mutex<Option<Quit>> = Mutex::new(None);

/// Quit begins.
pub fn begin() {
    let now = Instant::now();
    *QUIT.locked() = Some(Quit { begun: now, last: now, steps: Vec::new() });
}

/// The step `name` is over: it took the time since the one before.
pub fn step(name: &'static str) {
    if let Some(quit) = QUIT.locked().as_mut() {
        quit.step(name, Instant::now());
    }
}

/// Quit is over but for the end of the service's own process: said when it was slow, with when each program ended and was gone.
pub fn done(programs: Vec<Left>) {
    let Some(quit) = QUIT.locked().take() else { return };
    let took = quit.begun.elapsed();
    if took < SLOW {
        return;
    }
    log_warn!("quitting took {took} ms: {steps}; {programs}", took = took.as_millis() as u64, steps = Took(quit.steps), programs = programs_said(&programs)); // i18n: not shown (a log's line)
}

/// Quit is past its limit: what it did, and how long it has been at the step it does not come out of.
pub fn given_up() {
    let Some(mut quit) = QUIT.locked().take() else { return };
    quit.step("not over", Instant::now()); // i18n: not shown (a log's line)
    log_warn!("quitting is given up: {steps}", steps = Took(quit.steps)); // i18n: not shown (a log's line)
}

impl Quit {
    fn step(&mut self, name: &'static str, now: Instant) {
        let took = now.saturating_duration_since(self.last);
        self.last = now;
        if took >= WORTH_SAYING {
            self.steps.push((name, "", took));
        }
    }
}

/// A program of the app as Quit saw it leave, from Quit's begin on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Left {
    pub what: &'static str,
    /// None of its own code ran any more (Windows says so before it has let go of it).
    pub ended: Option<Duration>,
    /// It had to end itself, held at something ([`crate::ipc::held_at`]).
    pub held: Option<&'static str>,
    /// Nothing was left of it.
    pub gone: Option<Duration>,
}

fn programs_said(programs: &[Left]) -> Took {
    let mut said = Vec::new();
    for p in programs {
        match (p.ended, p.gone) {
            (_, Some(gone)) if gone < WORTH_SAYING => {}
            (Some(ended), Some(gone)) => said.extend([(p.what, p.held.unwrap_or(" ended after"), ended), (p.what, " gone after", gone)]), // i18n: not shown (a log's words)
            (None, Some(gone)) => said.push((p.what, " gone after", gone)), // i18n: not shown (a log's words)
            (Some(ended), None) => {
                said.push((p.what, " still there, ended after", ended)); // i18n: not shown (a log's words)
                // (What it was held at is why it was slow, gone or not: 60141.)
                said.extend(p.held.map(|held| (p.what, held, ended)));
            }
            (None, None) => said.push((p.what, " still runs", Duration::ZERO)), // i18n: not shown (a log's words)
        }
    }
    Took(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line names what took the time and nothing else, in the source's own words.
    #[test]
    fn a_slow_quit_says_its_long_steps_and_when_each_program_was_gone() {
        let ms = Duration::from_millis;
        let begun = Instant::now();
        let mut quit = Quit { begun, last: begun, steps: Vec::new() };
        quit.step("the links", begun + ms(3));
        quit.step("the capture", begun + ms(903));
        quit.step("the settings", begun + ms(910));
        quit.step("the programs", begun + ms(4206));
        assert_eq!(Took(quit.steps).to_string(), "the capture 900 ms, the programs 3296 ms");
        let left = |what, ended, gone| Left { what, ended, held: None, gone };
        let mut programs = [left("capture worker", Some(ms(20)), Some(ms(30))), left("window", Some(ms(3027)), Some(ms(3848))), left("overlay", Some(ms(90)), None), left("voice worker", None, None)];
        assert_eq!(
            programs_said(&programs).to_string(),
            "window ended after 3027 ms, window gone after 3848 ms, overlay still there, ended after 90 ms, voice worker still runs 0 ms"
        );
        programs[1].held = crate::ipc::held_at(0x4C56_0000);
        assert!(programs_said(&programs).to_string().starts_with("window ended with its own thread held, after 3027 ms, window gone after"));
        programs[2].held = crate::ipc::held_at(0x4C56_0000);
        assert!(programs_said(&programs).to_string().contains("overlay still there, ended after 90 ms, overlay ended with its own thread held, after 90 ms, voice worker"));
        assert_eq!(programs_said(&[]).to_string(), "nothing");
    }
}
