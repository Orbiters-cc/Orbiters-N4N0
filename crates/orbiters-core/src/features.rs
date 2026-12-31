//! Member-scoped feature checks use only the Orbiters client and credential.
use crate::account::Api;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const VRCHAT_LOGIN: &str = "n4n0-vrchat-login";
/// The app's add-on. No rule names it on the server: owners pass every feature there,
/// everybody else has no rule and is refused, which is what "owners only, for now" means, on production and on
/// development alike. A rule on the server would widen it without a release of the app.
pub const VRCHAT_BRIDGE: &str = "n4n0-vrchat-bridge";
/// N4N0 calls (contracts `Docs/n4n0-calls.md`, "Who has calls"): off for everyone until an administrator switches an
/// account on. Without it Call shows as "Coming soon" and the calls API refuses the account (`not_enabled`).
pub const N4N0_CALLS: &str = "n4n0-calls";
/// What N4N0's assistant may do from an account: everything sent from or acting on the VRChat or the Orbiters account, joining or
/// starting somewhere (its intents of risk class b). Without it those are not offered to it, are refused when asked for, and the
/// page where the person does it opens instead. Off for everyone until an administrator switches an account on (owners pass).
pub const N4N0_ASSISTANT_ACTIONS: &str = "n4n0-assistant-actions";
/// New Year's Day before its date (`crate::new_year`). As [`VRCHAT_BRIDGE`], no rule names it on the server: owners pass, everybody else is
/// refused.
pub const NEW_YEAR_TRIAL: &str = "n4n0-new-year";
pub const REFRESH: Duration = Duration::from_secs(3 * 60 * 60);
#[derive(Deserialize)]
struct Reply {
    features: HashMap<String, bool>,
}
impl Api {
    pub fn vrchat_login_feature(&self, token: &str) -> anyhow::Result<bool> {
        self.member_feature(token, VRCHAT_LOGIN)
    }

    /// Whether the member `token` belongs to has the feature `name` (a plain name: letters, digits, `-`), as this server
    /// says now. A name the server does not mention is refused.
    pub fn member_feature(&self, token: &str, name: &str) -> anyhow::Result<bool> {
        let response = self.agent().get(&self.url(&format!("features/mine?names={name}"))).header("Authorization", &format!("Bearer {token}")).call()?;
        let reply: Reply = Self::json(response)?;
        Ok(reply.features.get(name).copied().unwrap_or(false))
    }
}
/// Fails closed at expiry. An offline refresh cannot keep an old grant alive indefinitely.
#[derive(Default)]
pub struct FeatureCache {
    checked: Option<Instant>,
    allowed: bool,
}
impl FeatureCache {
    pub fn set(&mut self, allowed: bool) {
        self.checked = Some(Instant::now());
        self.allowed = allowed;
    }
    pub fn due(&self) -> bool {
        self.checked.is_none_or(|t| t.elapsed() >= REFRESH)
    }
    pub fn allowed(&self) -> bool {
        self.allowed && !self.due()
    }
}
/// Whether an answer about a feature is "no answer" (the server out of reach, down, timing out): not a yes, and not a no
/// either. A credential the server refuses (401, 403, 404, 425) is a no.
pub fn out_of_reach(answer: &anyhow::Result<bool>) -> bool {
    answer.as_ref().err().is_some_and(|e| !e.downcast_ref::<crate::account::ApiError>().is_some_and(|a| matches!(a.status, 401 | 403 | 404 | 425)))
}

/// A feature that keeps being asked for, for something that acts while it is granted: unlike [`FeatureCache`], asked again
/// every `refresh` and good for `lifetime` from the last answer that said yes, so a refusal ends it at the next look, a
/// server out of reach only once the proof is too old, and nothing here survives the process.
#[derive(Debug)]
pub struct Grant {
    refresh: Duration,
    lifetime: Duration,
    /// When the server last said yes.
    proof: Option<Instant>,
    /// When it was last asked, whatever came of it.
    asked: Option<Instant>,
    /// The last answer was a no (not "no answer").
    refused: bool,
    /// How long to wait after no answer.
    again: Duration,
    /// Since when this computer has had no network, no server having answered meanwhile.
    no_network_since: Option<Instant>,
}

impl Grant {
    /// How long to wait after asking and getting no answer. (A no waits `refresh`, as a yes does: batch 1297, the app of a member
    /// without a feature asked for it every 30 seconds for as long as it ran.)
    const RETRY: Duration = Duration::from_secs(30);
    /// The longest where this computer has no network, for [`no_network::SOON_FOR`](crate::no_network::SOON_FOR): no server was
    /// asked, and it is back at any moment. Then twice as long each time, up to [`Self::RETRY`].
    const NO_NETWORK_RETRY: Duration = Duration::from_secs(5);

    pub fn new(refresh: Duration, lifetime: Duration) -> Self {
        Self { refresh, lifetime, proof: None, asked: None, refused: false, again: Self::RETRY, no_network_since: None }
    }

    /// What the server answered, now: yes, no, or (an error) no answer.
    pub fn answered(&mut self, answer: &anyhow::Result<bool>, now: Instant) {
        self.asked = Some(now);
        self.refused = matches!(answer, Ok(false)) || (answer.is_err() && !out_of_reach(answer));
        if answer.as_ref().map_or_else(|e| e.is::<crate::account::ApiError>(), |_| true) {
            self.no_network_since = None;
        }
        self.again = if answer.as_ref().err().and_then(|e| e.downcast_ref::<ureq::Error>()).is_some_and(crate::no_network::no_network) {
            let since = *self.no_network_since.get_or_insert(now);
            if now.saturating_duration_since(since) < crate::no_network::SOON_FOR {
                // Half to the whole of it, by chance: not everybody behind one connection in the same second.
                Self::NO_NETWORK_RETRY.mul_f64(0.5 + f64::from(crate::pipeline::random()) / 131072.0)
            } else {
                (self.again * 2).min(Self::RETRY)
            }
        } else {
            Self::RETRY
        };
        match answer {
            Ok(true) => self.proof = Some(now),
            Ok(false) => self.proof = None,
            Err(_) if out_of_reach(answer) => {}
            // A credential the server refuses (signed out everywhere, expired) is a no, not "out of reach".
            Err(_) => self.proof = None,
        }
    }

    /// How long the last yes still holds (nothing without one).
    pub fn remaining(&self, now: Instant) -> Duration {
        self.proof.map_or(Duration::ZERO, |t| self.lifetime.saturating_sub(now.duration_since(t)))
    }

    /// Whether to ask the server now.
    pub fn due(&self, now: Instant) -> bool {
        self.wait(now).is_zero()
    }

    /// How long until then.
    pub fn wait(&self, now: Instant) -> Duration {
        let every = if self.proof.is_some() || self.refused { self.refresh } else { self.again.min(self.refresh) };
        self.asked.map_or(Duration::ZERO, |t| every.saturating_sub(now.duration_since(t)))
    }

    /// Whether the feature is granted now: the server said yes, recently enough.
    pub fn allowed(&self, now: Instant) -> bool {
        self.proof.is_some_and(|t| now.duration_since(t) < self.lifetime)
    }

    /// Whether the server's last answer was a no (a refused credential included), not "out of reach".
    pub fn refused(&self) -> bool {
        self.refused
    }

    /// Asked, and no yes that still holds came of it, and no no either: the server is out of reach (or its last yes is too
    /// old while it is).
    pub fn unanswered(&self, now: Instant) -> bool {
        self.asked.is_some() && !self.refused && !self.allowed(now)
    }

    /// Asked again at the next look, whatever its clock says (the person's "Try again"). Its last answer stands meanwhile.
    pub fn ask_again(&mut self) {
        self.asked = None;
        self.no_network_since = None;
    }

    /// The computer woke: where there was no network before, it is asked again at the next look, and soon again after that.
    /// Whether it will be. (A yes keeps its time.)
    pub fn woke(&mut self) -> bool {
        let again = self.no_network_since.take().is_some() && self.proof.is_none();
        if again {
            self.ask_again();
        }
        again
    }

    /// A page the feature is on was opened: a no is asked again at the next look, unless it was given a moment ago (pages opened one
    /// after another). Whether it will be. A yes, and a server out of reach, keep their own time.
    pub fn page_opened(&mut self, now: Instant) -> bool {
        let again = self.refused && self.asked.is_none_or(|t| now.duration_since(t) >= Self::RETRY);
        if again {
            self.ask_again();
        }
        again
    }

    /// The last yes ends now, whatever its age, for what may not go on while the server is out of reach. When the server is asked
    /// again does not change with it.
    pub fn end(&mut self) {
        self.proof = None;
    }

    /// Back to knowing nothing (another account, another server).
    pub fn forget(&mut self) {
        self.proof = None;
        self.asked = None;
        self.refused = false;
        self.no_network_since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feature_is_opt_in_and_expires() {
        let mut c = FeatureCache::default();
        assert!(!c.allowed());
        c.set(true);
        assert!(c.allowed());
        c.checked = Some(Instant::now() - REFRESH);
        assert!(!c.allowed());
        c.set(false);
        assert!(!c.allowed());
    }
    #[test]
    fn a_grant_ends_with_a_refusal_at_once_and_without_an_answer_when_too_old() {
        let (refresh, lifetime) = (Duration::from_secs(300), Duration::from_secs(1800));
        let start = Instant::now();
        let mut grant = Grant::new(refresh, lifetime);
        assert!(!grant.allowed(start), "nothing without an answer");
        assert!(grant.due(start));
        grant.answered(&Ok(true), start);
        assert!(grant.allowed(start));
        assert!(!grant.due(start + Duration::from_secs(10)));
        assert!(grant.due(start + refresh));
        // Out of reach: it stands while the proof is recent, is asked again soon, and goes when the proof is old.
        grant.answered(&Err(anyhow::anyhow!("no route")), start + refresh);
        assert!(grant.allowed(start + refresh));
        assert!(grant.allowed(start + lifetime - Duration::from_secs(1)));
        assert!(!grant.allowed(start + lifetime), "fails closed once the proof is too old");
        // No more: gone at once, whatever the last proof was.
        let mut grant = Grant::new(refresh, lifetime);
        grant.answered(&Ok(true), start);
        grant.answered(&Ok(false), start + Duration::from_secs(1));
        assert!(!grant.allowed(start + Duration::from_secs(1)));
        // The server refusing the credential is a no, not a server out of reach.
        let mut grant = Grant::new(refresh, lifetime);
        grant.answered(&Ok(true), start);
        grant.answered(&Err(crate::account::ApiError { status: 401, message: "expired".into(), code: None }.into()), start + Duration::from_secs(1));
        assert!(!grant.allowed(start + Duration::from_secs(1)));
        // Another account starts from nothing.
        let mut grant = Grant::new(refresh, lifetime);
        grant.answered(&Ok(true), start);
        grant.forget();
        assert!(!grant.allowed(start) && grant.due(start));
    }
    /// Batch 1297: a no is asked again when a yes would be, no answer after 30 seconds; a page opened asks a no again at once, but
    /// not one given a moment ago.
    #[test]
    fn a_no_waits_as_long_as_a_yes_and_only_no_answer_is_asked_again_soon() {
        let refresh = Duration::from_secs(300);
        let seconds = Duration::from_secs;
        let start = Instant::now();
        let unreachable = || -> anyhow::Result<bool> { Err(anyhow::anyhow!("no route")) };
        let refused = |status: u16| -> anyhow::Result<bool> { Err(crate::account::ApiError { status, message: String::new(), code: None }.into()) };
        let new = || Grant::new(refresh, seconds(900));
        for no in [Ok(false), refused(401), refused(403)] {
            let mut grant = new();
            grant.answered(&no, start);
            assert_eq!(grant.wait(start), refresh, "{no:?}");
            assert!(!grant.due(start + seconds(299)) && grant.due(start + refresh), "{no:?}");
        }
        for none in [unreachable(), refused(502)] {
            let mut grant = new();
            grant.answered(&none, start);
            assert_eq!(grant.wait(start), Grant::RETRY, "{none:?}");
        }
        // A no, then the server out of reach: soon again, as nothing is known of it now.
        let mut grant = new();
        grant.answered(&Ok(false), start);
        grant.answered(&unreachable(), start + refresh);
        assert_eq!(grant.wait(start + refresh), Grant::RETRY);
        // A yes ended for want of an answer: soon again too; one ended by a no is not.
        let mut grant = new();
        grant.answered(&Ok(true), start);
        grant.answered(&unreachable(), start + refresh);
        grant.end();
        assert!(!grant.allowed(start + refresh));
        assert_eq!(grant.wait(start + refresh), Grant::RETRY);
        // The page opened.
        let mut grant = new();
        assert!(!grant.page_opened(start), "never asked: due anyway");
        grant.answered(&Ok(false), start);
        assert!(!grant.page_opened(start + seconds(29)) && !grant.due(start + seconds(29)), "just told no");
        assert!(grant.page_opened(start + seconds(31)) && grant.due(start + seconds(31)));
        assert!(grant.refused(), "the no stands until it is answered");
        grant.answered(&Ok(true), start + seconds(32));
        assert!(!grant.page_opened(start + seconds(90)) && !grant.due(start + seconds(90)), "a yes keeps its time");
        // Another account starts from nothing.
        grant.answered(&Ok(false), start + seconds(100));
        grant.forget();
        assert!(grant.due(start + seconds(100)));
    }
    /// Without a network here it is asked again within 5 s, not after the 30 of a server that does not answer: for five minutes,
    /// then less and less often, until the computer wakes or the person tries again.
    #[test]
    fn a_computer_without_a_network_asks_again_soon() {
        let start = Instant::now();
        let mut grant = Grant::new(Duration::from_secs(300), Duration::from_secs(900));
        grant.answered(&Err(ureq::Error::HostNotFound.into()), start);
        assert!(grant.wait(start) >= Grant::NO_NETWORK_RETRY / 2 && grant.wait(start) <= Grant::NO_NETWORK_RETRY, "{:?}", grant.wait(start));
        grant.answered(&Err(ureq::Error::Timeout(ureq::Timeout::Connect).into()), start);
        assert_eq!(grant.wait(start), Grant::RETRY, "a server that does not answer");
        let offline = |grant: &mut Grant, now| {
            grant.answered(&Err(ureq::Error::HostNotFound.into()), now);
            grant.wait(now)
        };
        let mut now = start;
        while now < start + Duration::from_secs(300) {
            let wait = offline(&mut grant, now);
            assert!(wait <= Grant::NO_NETWORK_RETRY, "{wait:?}");
            now += wait;
        }
        let later: Vec<_> = (0..4).map(|_| offline(&mut grant, now)).collect();
        assert!(later.is_sorted() && later[0] >= Grant::NO_NETWORK_RETRY && later[3] == Grant::RETRY, "{later:?}");
        assert!(grant.woke() && grant.due(now) && offline(&mut grant, now) <= Grant::NO_NETWORK_RETRY);
    }
    #[test]
    fn checks_the_member_feature_with_only_the_orbiters_credential() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        for (status, body, expected) in [
            (200, r#"{"features":{"n4n0-vrchat-login":true}}"#, Some(true)),
            (200, r#"{"features":{"n4n0-vrchat-login":false}}"#, Some(false)),
            (200, r#"{"features":{}}"#, Some(false)),
            (200, r#"{"features":{"n4n0-vrchat-login":"true"}}"#, None),
            (401, r#"{"message":"expired"}"#, None),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    let n = stream.read(&mut buffer).unwrap();
                    assert_ne!(n, 0);
                    request.extend_from_slice(&buffer[..n]);
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.starts_with("get /features/mine?names=n4n0-vrchat-login "));
                assert!(request.contains("authorization: bearer orbiters-test"));
                assert!(!request.contains("cookie:"));
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            });
            assert_eq!(api.vrchat_login_feature("orbiters-test").ok(), expected);
            server.join().unwrap();
        }
    }
}
