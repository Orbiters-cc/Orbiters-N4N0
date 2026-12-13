//! Failures that are a state for a while before they are a problem (field reports, batch 1209): VRChat's OSCQuery does not
//! answer while it loads a world or quits, and Orbiters' live streams end or answer 502 while its server restarts. A single
//! miss says nothing; misses that went on for [`Streak::after`] are worth one warning, said once per streak with how many
//! there were, and a line when it is over.

use std::time::{Duration, Instant};

/// Consecutive failures of one thing, and whether the log has been told.
#[derive(Debug)]
pub(crate) struct Streak {
    /// How long failures must go on before they are said.
    after: Duration,
    since: Option<Instant>,
    count: u32,
    said: bool,
}

/// What the log is to say now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Say {
    /// Nothing: a miss within the streak's grace, or one already said.
    Nothing,
    /// The streak lasted: `count` failures over `lasted`. Said once per streak.
    Lasted { count: u32, lasted: Duration },
    /// A streak that had been said is over, after `count` failures over `lasted`.
    Recovered { count: u32, lasted: Duration },
}

impl Streak {
    pub(crate) const fn new(after: Duration) -> Self {
        Self { after, since: None, count: 0, said: false }
    }

    /// One more failure at `now`.
    pub(crate) fn failed(&mut self, now: Instant) -> Say {
        let since = *self.since.get_or_insert(now);
        self.count = self.count.saturating_add(1);
        let lasted = now.saturating_duration_since(since);
        if self.said || lasted < self.after {
            return Say::Nothing;
        }
        self.said = true;
        Say::Lasted { count: self.count, lasted }
    }

    /// A success at `now` (or the thing is no longer asked for): the streak ends; said only when its start was.
    pub(crate) fn ended(&mut self, now: Instant) -> Say {
        let said = std::mem::take(&mut self.said);
        let count = std::mem::take(&mut self.count);
        let since = self.since.take();
        match since {
            Some(since) if said => Say::Recovered { count, lasted: now.saturating_duration_since(since) },
            _ => Say::Nothing,
        }
    }

    /// Failures in the streak so far.
    pub(crate) fn count(&self) -> u32 {
        self.count
    }

    /// Marks the streak said now, whatever its length (a failure that is no passing state): true when it was not yet.
    fn say_now(&mut self) -> bool {
        !std::mem::replace(&mut self.said, true)
    }
}

/// How long a live connection to Orbiters may fail before the log says so (batch 1209). A restart of Orbiters' server
/// answers 502 for some seconds to a minute; a stream that ends is opened again within seconds. Two minutes is past both.
pub(crate) const LIVE_SAID_AFTER: Duration = Duration::from_secs(120);

/// Whether a failed request to Orbiters is what a server restart or the end of a connection looks like: the stream ended
/// (`UnexpectedEof`) or broke, the server could not be reached or timed out, or the proxy in front of it answered 502, 503
/// or 504. Anything else (a 400, a 403, an answer that could not be read) is said at once.
pub(crate) fn passing(e: &anyhow::Error) -> bool {
    let gateway = |status: u16| matches!(status, 502..=504);
    e.chain().any(|c| {
        if c.is::<std::io::Error>() {
            return true;
        }
        if let Some(api) = c.downcast_ref::<orbiters_core::account::ApiError>() {
            return gateway(api.status);
        }
        match c.downcast_ref::<ureq::Error>() {
            Some(ureq::Error::StatusCode(status)) => gateway(*status),
            Some(ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::BodyStalled) => true,
            _ => false,
        }
    })
}

/// A live connection to Orbiters (an event stream, a presence, a status read) that is opened again quietly: failures that
/// are [`passing`] are said only once they lasted [`LIVE_SAID_AFTER`], once per streak with their count; any other is said
/// at once (once per streak). A streak that was said ends with a line.
pub(crate) struct Quiet {
    what: &'static str,
    streak: std::sync::Mutex<Streak>,
}

impl Quiet {
    pub(crate) const fn new(what: &'static str) -> Self {
        Self { what, streak: std::sync::Mutex::new(Streak::new(LIVE_SAID_AFTER)) }
    }

    pub(crate) fn failed(&self, e: &anyhow::Error) {
        self.failed_at(Instant::now(), e);
    }

    /// A failure at `now`: true when the log was told.
    pub(crate) fn failed_at(&self, now: Instant, e: &anyhow::Error) -> bool {
        use orbiters_core::app_log::Word;
        use orbiters_core::locks::*;
        let mut streak = self.streak.locked();
        let say = streak.failed(now);
        let what = Word(self.what);
        if let Say::Lasted { count, lasted } = say {
            orbiters_core::log_warn!("{what}: failing for {lasted:?} ({count} tries in a row), the last: {e:#}", what = what, lasted = lasted, count = count, e = e);
            return true;
        }
        if !passing(e) && streak.say_now() {
            orbiters_core::log_warn!("{what}: {e:#}", what = what, e = e);
            return true;
        }
        false
    }

    pub(crate) fn answered(&self) {
        self.answered_at(Instant::now());
    }

    /// Orbiters answered at `now`: true when the end of a streak that had been said was told.
    pub(crate) fn answered_at(&self, now: Instant) -> bool {
        use orbiters_core::locks::*;
        let say = self.streak.locked().ended(now);
        let Say::Recovered { count, lasted } = say else { return false };
        orbiters_core::log_info!("{what}: working again after {count} failed tries over {lasted:?}", what = orbiters_core::app_log::Word(self.what), count = count, lasted = lasted);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misses_are_said_once_when_they_last_and_again_when_they_end() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut streak = Streak::new(Duration::from_secs(60));
        // A world loads: 20 s of misses, then an answer. Nothing to say at all.
        for s in (0..20).step_by(2) {
            assert_eq!(streak.failed(at(s)), Say::Nothing);
        }
        assert_eq!(streak.ended(at(20)), Say::Nothing);
        assert_eq!(streak.count(), 0);
        // VRChat stuck: misses every 2 s from 100 s on. Said at 60 s, once, with the count; then the recovery.
        let mut said = Vec::new();
        for s in (100..200).step_by(2) {
            let say = streak.failed(at(s));
            if say != Say::Nothing {
                said.push((s, say));
            }
        }
        assert_eq!(said, [(160, Say::Lasted { count: 31, lasted: Duration::from_secs(60) })]);
        assert_eq!(streak.ended(at(200)), Say::Recovered { count: 50, lasted: Duration::from_secs(100) });
        // A new streak starts afresh.
        assert_eq!(streak.failed(at(300)), Say::Nothing);
        assert_eq!(streak.count(), 1);
    }

    fn api(status: u16) -> anyhow::Error {
        anyhow::Error::new(orbiters_core::account::ApiError { status, message: String::new(), code: None }).context("presence")
    }

    #[test]
    fn a_server_restart_is_passing_and_a_refusal_is_not() {
        assert!(passing(&std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into()));
        assert!(passing(&api(502)) && passing(&api(503)) && passing(&api(504)));
        assert!(passing(&ureq::Error::StatusCode(502).into()));
        assert!(passing(&ureq::Error::Io(std::io::ErrorKind::ConnectionReset.into()).into()));
        assert!(!passing(&api(400)) && !passing(&api(403)) && !passing(&api(500)));
        assert!(!passing(&ureq::Error::StatusCode(404).into()));
        assert!(!passing(&anyhow::anyhow!("an answer that could not be read")));
    }

    /// Batch 1209: "calls events: UnexpectedEof", "calls presence: HTTP 502"… at every server restart. A restart is now
    /// quiet; two minutes of it are said once, and its end.
    #[test]
    fn live_connections_reconnect_quietly_and_say_what_lasts() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let quiet = Quiet::new("calls events");
        let eof = || anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        // A restart: the stream ends, 502 for 40 s, then it answers. Nothing said.
        assert!(!quiet.failed_at(at(0), &eof()));
        for s in (5..45).step_by(5) {
            assert!(!quiet.failed_at(at(s), &api(502)));
        }
        assert!(!quiet.answered_at(at(45)));
        // A server down for long: said once past two minutes, then its end.
        let said: Vec<u64> = (100..400).step_by(10).filter(|&s| quiet.failed_at(at(s), &api(503))).collect();
        assert_eq!(said, [220]);
        assert!(quiet.answered_at(at(400)));
        // A refusal is no passing state: said at once, once for the streak.
        assert!(quiet.failed_at(at(500), &api(400)));
        assert!(!quiet.failed_at(at(510), &api(400)));
        assert!(quiet.answered_at(at(520)));
    }
}
