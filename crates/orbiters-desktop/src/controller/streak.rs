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
    /// A definitive failure must still be reported after a prolonged interruption.
    definitive: bool,
    /// The last observed failure.
    last: Option<Instant>,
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
        Self { after, since: None, count: 0, said: false, definitive: false, last: None }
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
        self.last = None;
        self.definitive = false;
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

}

/// How long a live connection to Orbiters may fail before the log says so (batch 1209). A restart of Orbiters' server
/// answers 502 for some seconds to a minute; a stream that ends is opened again within seconds. Two minutes is past both.
pub(crate) const LIVE_SAID_AFTER: Duration = Duration::from_secs(120);

/// Coalesce simultaneous prolonged background failures across services for this long.
pub(crate) const STALE: Duration = Duration::from_secs(15 * 60);

/// Whether a failed request to Orbiters is what a server restart or the end of a connection looks like: the stream ended
/// (`UnexpectedEof`) or broke, the server could not be reached or timed out, or the proxy in front of it answered 502, 503
/// or 504. Anything else (a 400, a 403, an answer that could not be read) is said at once.
pub(crate) fn passing(e: &anyhow::Error) -> bool {
    if let Some(a) = e.downcast_ref::<crate::overlay::worlds::catalog::Answered>() {
        return passing_status(a.status);
    }
    e.chain().any(|c| {
        if c.is::<std::io::Error>() {
            return true;
        }
        if let Some(api) = c.downcast_ref::<orbiters_core::account::ApiError>() {
            return passing_status(api.status);
        }
        if let Some(a) = c.downcast_ref::<crate::overlay::worlds::catalog::Answered>() {
            return passing_status(a.status);
        }
        c.downcast_ref::<ureq::Error>().is_some_and(passing_ureq)
    })
}

/// [`passing`] of a request's own error: no answer (the computer offline, a timeout, a connection cut, its TLS cut short
/// on the way), or the proxy in front of Orbiters answering for it while it restarts.
pub(crate) fn passing_ureq(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::StatusCode(status) => passing_status(*status),
        ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::BodyStalled => true,
        // A handshake cut on the way (production 12-13, "HTTP: NativeTls"); a certificate Orbiters' server got wrong is
        // said too, once it lasted.
        #[cfg(not(any(target_os = "android", target_os = "linux")))]
        ureq::Error::NativeTls(_) => true,
        // An answer cut in the middle of what was packed (60221: the first request after the computer woke).
        ureq::Error::Decompress(..) => true,
        _ => false,
    }
}

/// An HTTP status that says no answer came from Orbiters itself: 0 (none at all, as the messages' requests say it), 502 to
/// 504 from its proxy, 520 to 527 (525: no TLS with Orbiters' server, 60177) or 530 from Cloudflare's (production 12-12 and 12-13: "HTTP 522" while the server restarted).
pub(crate) fn passing_status(status: u16) -> bool {
    matches!(status, 0 | 502..=504 | 520..=527 | 530)
}

/// Whether a failure is this computer having no network at all (no name resolved, no route): never a problem of Orbiters'
/// nor of the app, however long it lasts (production 12-12..12-14: "Uncategorized (os 11001)" from 9 accounts).
pub(crate) fn offline(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        let io = match c.downcast_ref::<ureq::Error>() {
            Some(ureq::Error::HostNotFound) => return true,
            Some(ureq::Error::Io(io)) => Some(io),
            _ => c.downcast_ref::<std::io::Error>(),
        };
        io.is_some_and(offline_io)
    })
}

/// [`offline`] of a request's own error.
pub(crate) fn offline_ureq(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::HostNotFound => true,
        ureq::Error::Io(io) => offline_io(io),
        _ => false,
    }
}

fn offline_io(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    // Windows' sockets: no such host (11001), try again (11002), network down (10050) or unreachable (10051), host
    // unreachable (10065).
    matches!(e.raw_os_error(), Some(11001 | 11002 | 10050 | 10051 | 10065)) || matches!(e.kind(), NetworkDown | NetworkUnreachable | HostUnreachable)
}

/// Whether VRChat gave no answer: not in time, not reached, its servers' own trouble, or its word to wait (its rate limit). The person is told where they asked.
pub(crate) fn vrchat_unanswered(e: &anyhow::Error) -> bool {
    use orbiters_core::vrchat_api::Error;
    matches!(e.downcast_ref::<Error>(), Some(Error::DeadlineExceeded | Error::Unavailable | Error::RateLimited(_))) || offline(e) || passing(e)
}

/// Whether a request never reached the server, or its answer never came: what waits for the next time says nothing of the server. (A
/// certificate refused is not among them.)
pub(crate) fn unreached(e: &ureq::Error) -> bool {
    matches!(e, ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::BodyStalled)
}

/// [`unreached`] of any error.
fn no_answer(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<ureq::Error>().is_some_and(unreached))
}

/// A request nobody waits for (Orbiters told something on the way out): a failure that is [`passing_ureq`] is a line of
/// the log, any other a warning as [`OrLog::or_log`] says it (production 12-12..12-14: "Orbiters could not be told: HTTP:
/// timed out" from computers going offline).
///
/// [`OrLog::or_log`]: orbiters_core::app_log::OrLog::or_log
#[track_caller]
pub(crate) fn or_log_unless_passing<T>(result: Result<T, ureq::Error>, what: &'static str) {
    use orbiters_core::app_log::OrLog as _;
    match result {
        Err(e) if passing_ureq(&e) => orbiters_core::log_info!("{what}: {e}", what = orbiters_core::app_log::Word(what), e = e),
        result => result.or_log(what),
    }
}

/// Whether what is fetched to this computer's disk failed for want of Orbiters or the line: [`passing`], where a fault of the disk is an
/// `io::Error` too and none of that, and a download the line was lost of.
pub(crate) fn away(e: &anyhow::Error) -> bool {
    use orbiters_core::transfer::Ended;
    let has = |what: fn(&(dyn std::error::Error + 'static)) -> bool| e.chain().any(what);
    let disk = has(|c| c.is::<std::io::Error>()) && !has(|c| c.is::<ureq::Error>()) && !orbiters_core::account::connection_lost(e) && !offline(e);
    has(|c| matches!(c.downcast_ref(), Some(Ended::Lost { .. }))) || (passing(e) && !disk)
}

/// Rounds of one thing, minutes apart, of which so many in a row that found Orbiters [`away`] are worth one report.
pub(crate) struct Rounds {
    pub(crate) away: u32,
    pub(crate) said_at: u32,
}

impl Rounds {
    /// Whether the round that ended so is to be a report, not a line of the log. (This computer offline never is, as in [`Quiet::warns`].)
    pub(crate) fn says<T>(&mut self, made: &anyhow::Result<T>) -> bool {
        self.away = if made.as_ref().is_err_and(|e| away(e) && !offline(e)) { self.away + 1 } else { 0 };
        match made {
            Ok(_) => false,
            Err(e) => !away(e) || self.away == self.said_at,
        }
    }
}

/// [`or_log_unless_passing`] of what is fetched to the disk ([`away`]).
#[track_caller]
pub(crate) fn any_or_log_unless_passing<T>(result: anyhow::Result<T>, what: &'static str) {
    use orbiters_core::app_log::OrLog as _;
    match result {
        Err(e) if away(&e) => orbiters_core::log_info!("{what}: {e:#}", what = orbiters_core::app_log::Word(what), e = e),
        result => result.or_log(what),
    }
}

/// A live connection to Orbiters (an event stream, a presence, a status read) that is opened again quietly: failures that
/// are [`passing`] are said only once they lasted [`LIVE_SAID_AFTER`], once per streak with their count; any other is said
/// at once (once per streak). A streak that was said ends with a line.
pub(crate) struct Quiet {
    outage: &'static std::sync::Mutex<Option<Instant>>,
    what: &'static str,
    streak: std::sync::Mutex<Streak>,
    /// [`Quiet::warns_late`]: since when nothing answers, the last try, and whether it was said.
    unanswered: std::sync::Mutex<Option<(Instant, Instant, bool)>>,
}

impl Quiet {
    pub(crate) const fn new(what: &'static str) -> Self {
        // All background connections share one warning per interruption. A success on an unrelated
        // connection cannot reset another service's streak.
        static OUTAGE: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        Self::with_outage(what, &OUTAGE)
    }

    const fn with_outage(what: &'static str, outage: &'static std::sync::Mutex<Option<Instant>>) -> Self {
        Self { what, outage, streak: std::sync::Mutex::new(Streak::new(LIVE_SAID_AFTER)), unanswered: std::sync::Mutex::new(None) }
    }

    #[cfg(test)]
    pub(crate) fn isolated(what: &'static str) -> Self {
        Self::with_outage(what, Box::leak(Box::new(std::sync::Mutex::new(None))))
    }

    pub(crate) fn failed(&self, e: &anyhow::Error) {
        self.failed_at(Instant::now(), e);
    }

    /// A failure at `now`: true when the log was told.
    pub(crate) fn failed_at(&self, now: Instant, e: &anyhow::Error) -> bool {
        let Some((count, lasted)) = self.notice(now, offline(e), passing(e)) else { return false };
        let what = orbiters_core::app_log::Word(self.what);
        if count > 1 {
            orbiters_core::log_warn!("{what}: failing for {lasted:?} ({count} tries in a row), the last: {e:#}", what = what, lasted = lasted, count = count, e = e);
        } else {
            orbiters_core::log_warn!("{what}: {e:#}", what = what, e = e);
        }
        true
    }

    pub(crate) fn answered(&self) {
        self.answered_at(Instant::now());
    }

    /// For a request whose own line says more than this one would (what was kept, which file): whether its failure `e` is
    /// to be a warning (and so a diagnostics report) or a line of the log only. This computer offline never is; a
    /// [`passing`] failure is once it lasted [`LIVE_SAID_AFTER`], once per streak; any other at once, once per streak.
    /// Failures more than [`LIVE_SAID_AFTER`] apart are two streaks: a request asked only now and then never adds yesterday's
    /// failure to today's.
    pub(crate) fn warns(&self, e: &anyhow::Error) -> bool {
        self.warns_at(Instant::now(), offline(e), passing(e))
    }

    /// [`Self::warns`] of a read that [`no_answer`] came to: once, after an hour of it, and only while VRChat answers (`others`), as the fault is
    /// not this computer's connection then. (60276, 60277: a computer without one for an hour, which no error of its own calls offline.)
    pub(crate) fn warns_late(&self, e: &anyhow::Error) -> bool {
        self.warns_late_at(Instant::now(), e, orbiters_core::vrchat_api::answered_within(Duration::from_secs(5 * 60)))
    }

    fn warns_late_at(&self, now: Instant, e: &anyhow::Error, others: bool) -> bool {
        use orbiters_core::locks::*;
        if !no_answer(e) {
            return self.warns(e);
        }
        let mut unanswered = self.unanswered.locked();
        // (a computer that slept in between asked nothing)
        let (since, _, said) = unanswered.filter(|u| now.saturating_duration_since(u.1) < STALE).unwrap_or((now, now, false));
        let says = !said && others && !offline(e) && now.saturating_duration_since(since) >= Duration::from_secs(60 * 60);
        *unanswered = Some((since, now, said || says));
        says
    }

    /// [`Self::warns`] of a request's own error.
    pub(crate) fn warns_ureq(&self, e: &ureq::Error) -> bool {
        self.warns_at(Instant::now(), offline_ureq(e), passing_ureq(e))
    }

    /// [`Self::warns`] for a request that says its failure by HTTP status alone (0: no answer, [`passing_status`]).
    pub(crate) fn warns_status(&self, status: u16) -> bool {
        self.warns_answer(status, false)
    }

    /// [`Self::warns_status`] of a request that knows whether this computer had a network at all.
    pub(crate) fn warns_answer(&self, status: u16, offline: bool) -> bool {
        self.warns_at(Instant::now(), offline, passing_status(status))
    }

    pub(crate) fn warns_at(&self, now: Instant, offline: bool, passing: bool) -> bool {
        self.notice(now, offline, passing).is_some()
    }

    fn notice(&self, now: Instant, offline: bool, passing: bool) -> Option<(u32, Duration)> {
        use orbiters_core::locks::*;
        let mut streak = self.streak.locked();
        // Sparse polls, sleep and DNS loss do not establish continuous service failure.
        if offline || streak.last.is_some_and(|last| now.saturating_duration_since(last) > LIVE_SAID_AFTER) {
            streak.ended(now);
        }
        if offline {
            return None;
        }
        streak.last = Some(now);
        if !passing && !streak.definitive {
            streak.definitive = true;
            streak.said = true;
            streak.failed(now);
            return Some((1, Duration::ZERO));
        }
        let Say::Lasted { count, lasted } = streak.failed(now) else { return None };
        if count < 3 {
            streak.said = false;
            return None;
        }
        let mut outage = self.outage.locked();
        if outage.is_some_and(|last| now.saturating_duration_since(last) < STALE) {
            return None;
        }
        *outage = Some(now);
        Some((count, lasted))
    }

    /// Orbiters answered at `now`: true when the end of a streak that had been said was told.
    pub(crate) fn answered_at(&self, now: Instant) -> bool {
        use orbiters_core::locks::*;
        *self.unanswered.locked() = None;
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

    /// 60416: VRChat's rate limit after a few avatars chosen in a minute was a report. An answer that says no is none of these.
    #[test]
    fn vrchat_s_word_to_wait_is_no_answer_of_its_own() {
        use orbiters_core::vrchat_api::Error;
        assert!(vrchat_unanswered(&Error::RateLimited(Duration::from_secs(9)).into()));
        assert!(!vrchat_unanswered(&Error::NotFound.into()) && !vrchat_unanswered(&Error::InvalidResponse.into()));
    }

    fn isolated(what: &'static str) -> Quiet {
        Quiet::with_outage(what, Box::leak(Box::new(std::sync::Mutex::new(None))))
    }

    #[test]
    fn one_outage_reports_once_across_background_services_but_keeps_real_errors() {
        let start = Instant::now();
        let a = isolated("calls");
        let b = Quiet::with_outage("messages", a.outage);
        for s in [0, 60] {
            for q in [&a, &b] {
                assert!(!q.warns_at(start + Duration::from_secs(s), false, true));
            }
        }
        let now = start + LIVE_SAID_AFTER;
        assert!(a.warns_at(now, false, true));
        assert!(!b.failed_at(now, &api(503)));
        assert!(b.failed_at(now, &api(500)));
        assert!(!b.failed_at(now, &api(500)));
    }

    fn api(status: u16) -> anyhow::Error {
        anyhow::Error::new(orbiters_core::account::ApiError { status, message: String::new(), code: None }).context("presence")
    }

    #[test]
    fn live_failures_do_not_bridge_idle_or_offline_periods() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let q = isolated("presence");
        assert!(!q.failed_at(start, &api(503)));
        assert!(!q.failed_at(at(1740), &api(503)));
        assert!(!q.failed_at(at(1800), &api(530)));
        assert!(q.failed_at(at(1860), &api(530)));
        assert!(!q.failed_at(at(1880), &api(530)));
        assert!(q.answered_at(at(1881)));
        for s in (1900..2200).step_by(30) {
            assert!(!q.failed_at(at(s), &ureq::Error::HostNotFound.into()));
        }
        assert!(!q.failed_at(at(2200), &api(503)));
        assert!(q.failed_at(at(2201), &api(500)));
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

    /// The light copies: Orbiters away is a report once it was so in every round, a fault of this computer's disk at once.
    #[test]
    fn a_disk_s_fault_is_said_at_once_and_orbiters_away_after_all_rounds() {
        use std::io::ErrorKind::*;
        let io = |kind: std::io::ErrorKind| anyhow::Error::from(std::io::Error::from(kind));
        let lost = || anyhow::Error::from(orbiters_core::transfer::Ended::Lost { kept: false });
        assert!(away(&api(503)) && away(&io(TimedOut)) && away(&ureq::Error::Io(PermissionDenied.into()).into()) && away(&lost()));
        assert!(!away(&io(PermissionDenied)) && !away(&io(StorageFull)) && !away(&io(NotFound)) && !away(&api(500)));
        let mut rounds = Rounds { away: 0, said_at: 3 };
        let mut says = |e: anyhow::Error| rounds.says(&Err::<(), _>(e));
        assert_eq!([says(api(503)), says(io(PermissionDenied)), says(api(503)), says(lost()), says(api(502)), says(api(502))], [false, true, false, false, true, false]);
        assert!(![0; 4].map(|_| says(ureq::Error::HostNotFound.into())).contains(&true), "offline");
    }

    /// Production 12-12..12-14 (issues cycle 2): 78 reports from 15 accounts were a computer offline, a timeout or Orbiters
    /// restarting behind Cloudflare (522). Cloudflare's 520-527 and "no answer" (0) pass; this computer without a network is
    /// its own state.
    #[test]
    fn cloudflare_answers_and_no_answer_pass_and_an_offline_computer_is_its_own_state() {
        for status in [0, 502, 503, 504, 520, 521, 522, 523, 524, 525, 526, 527] {
            assert!(passing_status(status), "{status}");
            assert!(passing(&api(status)) || status == 0, "{status}");
        }
        for status in [400, 401, 403, 404, 409, 429, 500, 501, 505, 528] {
            assert!(!passing_status(status), "{status}");
        }
        assert!(passing(&ureq::Error::StatusCode(522).into()));
        assert!(passing(&ureq::Error::Decompress("gzip", std::io::ErrorKind::UnexpectedEof.into()).into()), "60221");
        let (timed_out, start) = (anyhow::Error::from(ureq::Error::Timeout(ureq::Timeout::Connect)).context("whoami"), Instant::now());
        let said = |others| {
            let quiet = isolated("whoami");
            (0..=24).filter(|i| quiet.warns_late_at(start + Duration::from_secs(i * 300), &timed_out, others)).collect::<Vec<_>>()
        };
        assert_eq!((said(true), said(false)), (vec![12], vec![]), "60276: after an hour, once, and not of a computer without a connection");
        let no_host = || anyhow::Error::from(ureq::Error::Io(std::io::Error::from_raw_os_error(11001)));
        assert!(offline(&no_host()) && passing(&no_host()));
        assert!(offline(&ureq::Error::HostNotFound.into()));
        assert!(offline(&anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::NetworkUnreachable)).context("language")));
        assert!(!offline(&ureq::Error::Timeout(ureq::Timeout::Global).into()), "a timeout may be Orbiters'");
        assert!(!offline(&api(503)));
    }

    /// The same: a request's own line is a warning only when what failed is no passing state, or a passing one lasted two
    /// minutes; never for this computer offline; failures a quarter of an hour apart are two streaks.
    #[test]
    fn a_request_warns_for_what_lasts_or_is_no_passing_state() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let quiet = isolated("language with the account");
        // A timeout now and then: lines of the log only.
        assert!(!quiet.warns_at(at(0), false, true));
        assert!(!quiet.warns_at(at(60), false, true));
        // Still failing past two minutes: one warning, then quiet for the rest of the streak.
        assert!(quiet.warns_at(at(130), false, true));
        assert!(!quiet.warns_at(at(200), false, true));
        assert!(quiet.answered_at(at(210)));
        // Offline for an hour, a try every 5 min: never a warning.
        assert!((0..12).all(|i| !quiet.warns_at(at(1000 + i * 300), true, true)));
        quiet.answered_at(at(5000));
        // A refusal: said at once, once for its streak.
        assert!(quiet.warns_at(at(6000), false, false));
        assert!(!quiet.warns_at(at(6010), false, false));
        // Two timeouts 20 min apart, no success between (a look every 30 min while away): two streaks, no warning.
        let quiet = isolated("updates");
        assert!(!quiet.warns_at(at(0), false, true));
        assert!(!quiet.warns_at(at(1200), false, true));
        assert!(!quiet.warns_at(at(2400), false, true));
        // With an HTTP status alone.
        let messages = isolated("messages");
        // Production 12-23 and 12-24: a computer without a network, for hours, was a warning of the messages.
        for s in 0..60 {
            assert!(!messages.warns_at(at(s * 60), true, passing_status(0)));
        }
        assert!(offline_ureq(&ureq::Error::Io(std::io::Error::from_raw_os_error(if cfg!(windows) { 11001 } else { 0 }))) == cfg!(windows) && !offline_ureq(&ureq::Error::ConnectionFailed));
        assert!(!messages.warns_status(0) && !messages.warns_status(522));
        assert!(isolated("messages").warns_status(500));
    }

    /// Batch 1209: "calls events: UnexpectedEof", "calls presence: HTTP 502"… at every server restart. A restart is now
    /// quiet; two minutes of it are said once, and its end.
    #[test]
    fn live_connections_reconnect_quietly_and_say_what_lasts() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let quiet = isolated("calls events");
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
