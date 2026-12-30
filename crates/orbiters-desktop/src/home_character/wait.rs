//! How long the avatar on Home was waited for, step by step: one line of the log each time another one comes to stand there. It says
//! nothing of whose it is.
use orbiters_character::clock;
use orbiters_core::app_log::Plain;
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Wait {
    /// Since when it is waited for, and how many had come by then ([`super::view::View::came`]).
    since: Option<(Instant, u32)>,
    /// The same while it stands there with small pictures, waiting for the whole ones.
    whole: Option<Instant>,
    /// Another one was asked for while one stood there: when, how many had come by then, and whether it was ready before that.
    asked: Option<(Instant, u32, bool)>,
}

impl Wait {
    /// It begins to be read; `came` so far.
    pub fn begins(&mut self, came: u32) {
        if self.since.is_none() {
            clock::begin();
            self.since = Some((Instant::now(), came));
        }
    }

    /// It is read since `at` already.
    pub fn began(&mut self, came: u32, at: Instant) {
        self.since = Some((at, came));
    }

    pub fn ends(&mut self) {
        (self.since, self.whole, self.asked) = (None, None, None);
    }

    /// Another one takes the place of the one that stands there; `came` so far.
    pub fn asked(&mut self, came: u32, at: Instant) {
        self.asked = Some((at, came, false));
    }

    /// It did not have to be read.
    pub fn was_ready(&mut self) {
        if let Some(a) = &mut self.asked {
            a.2 = true;
        }
    }

    /// The one before it stands on after all.
    pub fn stays(&mut self) {
        if let Some((at, ..)) = self.asked.take() {
            log_info!("home character: the one before it is back after {ms} ms", ms = at.elapsed().as_millis()); // i18n: not shown (the log)
        }
    }

    /// Once a frame: the one that was waited for is on the page; `quick`, with small pictures for now.
    pub fn look(&mut self, came: u32, drawn: bool, quick: bool) {
        if let Some(since) = self.whole.take_if(|_| drawn && !quick) {
            log_info!("home character: with all of its pictures after {ms} ms", ms = since.elapsed().as_millis()); // i18n: not shown (the log)
        }
        if let Some((at, _, ready)) = self.asked.take_if(|(_, before, _)| drawn && *before != came) {
            log_info!("home character: another one stands there {ms} ms after it was asked for (ready before that: {ready})", ms = at.elapsed().as_millis(), ready = ready); // i18n: not shown (the log)
        }
        let Some((since, _)) = self.since.filter(|(_, before)| drawn && *before != came) else { return };
        (self.since, self.whole) = (None, quick.then_some(since));
        let whole = since.elapsed();
        let steps = said(&clock::seen(), since);
        clock::over();
        let born = orbiters_core::start_trace::age().map_or(0, |d| d.as_millis());
        log_info!("home character: on the page after {ms} ms, {born} ms after the program began: {steps}", ms = whole.as_millis(), born = born, steps = steps); // i18n: not shown (the log)
    }
}

/// The steps in the order they began: when, and how long each took; several of a kind as one, with what they took together. The
/// source's own words and numbers, so the log keeps all of it.
#[derive(Clone, Debug)]
struct Steps(Vec<(&'static str, usize, u128, u128)>);

impl fmt::Display for Steps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (what, times, began, took)) in self.0.iter().enumerate() {
            let many = if *times > 1 { format!(" x{times}") } else { String::new() };
            write!(f, "{}{what}{many} {began}+{took}", if i > 0 { ", " } else { "" })?;
        }
        Ok(())
    }
}

impl Plain for Steps {
    fn plain(&self) -> String {
        self.to_string()
    }
}

fn said(seen: &[(&'static str, Instant, Duration)], since: Instant) -> Steps {
    let mut steps: Vec<(&'static str, Instant, Duration, usize)> = vec![];
    for (what, over, took) in seen {
        let began = over.checked_sub(*took).unwrap_or(*over);
        match steps.iter_mut().find(|s| s.0 == *what) {
            Some(s) => (s.1, s.2, s.3) = (s.1.min(began), s.2 + *took, s.3 + 1),
            None => steps.push((what, began, *took, 1)),
        }
    }
    steps.sort_by_key(|s| s.1);
    Steps(steps.into_iter().map(|(what, began, took, times)| (what.trim(), times, began.saturating_duration_since(since).as_millis(), took.as_millis())).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_steps_of_a_kind_are_said_as_one() {
        let (t, ms) = (Instant::now(), Duration::from_millis);
        let seen = [("  decoded", t + ms(30), ms(10)), ("read", t + ms(12), ms(12)), ("  decoded", t + ms(35), ms(10))];
        assert_eq!(said(&seen, t).plain(), "read 0+12, decoded x2 20+20");
        assert_eq!(said(&[], t).plain(), "");
    }
}
