//! How long the avatar on Home was waited for, step by step: one line of the log each time another one comes to stand there. It says
//! nothing of whose it is.
use orbiters_character::clock;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Wait {
    /// Since when it is waited for, and how many had come by then ([`super::view::View::came`]).
    since: Option<(Instant, u32)>,
    /// The same while it stands there with small pictures, waiting for the whole ones.
    whole: Option<Instant>,
}

impl Wait {
    /// It begins to be read; `came` so far.
    pub fn begins(&mut self, came: u32) {
        if self.since.is_none() {
            clock::begin();
            self.since = Some((Instant::now(), came));
        }
    }

    pub fn ends(&mut self) {
        (self.since, self.whole) = (None, None);
    }

    /// Once a frame: the one that was waited for is on the page; `quick`, with small pictures for now.
    pub fn look(&mut self, came: u32, drawn: bool, quick: bool) {
        if let Some(since) = self.whole.take_if(|_| drawn && !quick) {
            log_info!("home character: with all of its pictures after {ms} ms", ms = since.elapsed().as_millis()); // i18n: not shown (the log)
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

/// The steps in the order they were over: when each began, and how long it took; several of a kind as one, with what they took together.
fn said(seen: &[(&'static str, Instant, Duration)], since: Instant) -> String {
    let mut steps: Vec<(&str, Instant, Duration, usize)> = vec![];
    for (what, over, took) in seen {
        let began = over.checked_sub(*took).unwrap_or(*over);
        match steps.iter_mut().find(|s| s.0 == *what) {
            Some(s) => (s.1, s.2, s.3) = (s.1.min(began), s.2 + *took, s.3 + 1),
            None => steps.push((what, began, *took, 1)),
        }
    }
    steps.sort_by_key(|s| s.1);
    let say = |(what, began, took, times): &(&str, Instant, Duration, usize)| {
        let many = if *times > 1 { format!(" x{times}") } else { String::new() };
        format!("{}{many} {}+{}", what.trim(), began.saturating_duration_since(since).as_millis(), took.as_millis())
    };
    steps.iter().map(say).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_steps_of_a_kind_are_said_as_one() {
        let (t, ms) = (Instant::now(), Duration::from_millis);
        let seen = [("  decoded", t + ms(30), ms(10)), ("read", t + ms(12), ms(12)), ("  decoded", t + ms(35), ms(10))];
        assert_eq!(said(&seen, t), "read 0+12, decoded x2 20+20");
        assert_eq!(said(&[], t), "");
    }
}
