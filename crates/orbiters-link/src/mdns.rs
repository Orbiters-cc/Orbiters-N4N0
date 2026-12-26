//! The `mdns-sd` daemon behind [`crate::lan`], with a brake of our own on what it sends: a daemon that cannot settle on a
//! name asks the network for one after another without end (seen on 2026-12-26: some 12 KB/s, and work for every device
//! around). Whatever the cause, such an announcement is ended and starts anew later; looking for the others goes on.

use crate::locked;
use mdns_sd::{IfKind, Receiver, RecvTimeoutError, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the daemon is asked whether it still probes for a name, and how soon again when it did. A probe is three
/// questions and a wait, one second in all however slow or busy the network is, after each new address; the daemon looks for
/// those every five seconds, which the second number must not be a multiple of: looks would fall in step with them.
const LOOK: Duration = Duration::from_secs(60);
const LOOK_AGAIN: Duration = Duration::from_secs(7);
/// So many looks in a row that find it probing are a probe that never ends.
const LOOKS: u32 = 4;
/// How long the announcement then stays away.
const REST: Duration = Duration::from_secs(30 * 60);
/// The daemon's own count of the names it probes for. Its events do not tell: a name lost while it is probed for, which
/// is what the endless kind does, is no `NameChange`.
const PROBES: &str = "dns-registry-probe";

#[derive(Default)]
struct Brake {
    /// Looks in a row that found the daemon probing.
    probing: u32,
    rests_until: Option<Instant>,
}

impl Brake {
    fn announces(&self) -> bool {
        self.rests_until.is_none()
    }

    /// Takes in how many names the daemon probes for now. True when [`Brake::announces`] changed.
    fn look(&mut self, probes: i64, now: Instant) -> bool {
        if let Some(until) = self.rests_until {
            if now >= until {
                self.rests_until = None;
            }
            return self.announces();
        }
        self.probing = if probes > 0 { self.probing + 1 } else { 0 };
        if self.probing == LOOKS {
            *self = Brake { probing: 0, rests_until: Some(now + REST) };
        }
        !self.announces()
    }

    fn next_look(&self) -> Duration {
        if self.probing > 0 { LOOK_AGAIN } else { LOOK }
    }
}

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    daemon: Mutex<Option<ServiceDaemon>>,
}

/// Ends the [`Mdns`] it came with when dropped.
pub(crate) struct Stop(Arc<Shared>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.stopped.store(true, Ordering::Release);
        if let Some(daemon) = locked(&self.0.daemon).take() {
            let _ = daemon.shutdown();
        }
    }
}

/// Looks for a service, and announces it unless [`Brake`] says otherwise.
pub(crate) struct Mdns {
    service: &'static str,
    announcement: Option<ServiceInfo>,
    /// `None` when the daemon ended or could not start: tried again at the next look.
    running: Option<(ServiceDaemon, Receiver<ServiceEvent>)>,
    brake: Brake,
    look: Instant,
    shared: Arc<Shared>,
}

impl Mdns {
    pub(crate) fn start(service: &'static str, announcement: Option<ServiceInfo>) -> Option<(Mdns, Stop)> {
        let shared = Arc::<Shared>::default();
        let mut mdns = Mdns { service, announcement, running: None, brake: Brake::default(), look: Instant::now() + LOOK, shared: shared.clone() };
        mdns.restart();
        mdns.running.is_some().then(|| (mdns, Stop(shared)))
    }

    /// A new daemon in place of the one there is: only that forgets the names it was probing for.
    fn restart(&mut self) {
        self.running = None;
        let mut current = locked(&self.shared.daemon);
        if let Some(old) = current.take() {
            let _ = old.shutdown();
        }
        if self.shared.stopped.load(Ordering::Acquire) {
            return;
        }
        let Ok(daemon) = ServiceDaemon::new() else { return };
        let announcement = self.announcement.clone().filter(|_| self.brake.announces());
        // Only IPv4 addresses are used of what is found (`crate::lan`), and an interface's several, changing IPv6 addresses
        // are what a daemon can take for another device's.
        let events = daemon
            .disable_interface(IfKind::IPv6)
            .and_then(|()| announcement.map_or(Ok(()), |a| daemon.register(a)))
            .and_then(|()| daemon.browse(self.service));
        match events {
            Ok(events) => {
                *current = Some(daemon.clone());
                self.running = Some((daemon, events));
            }
            Err(_) => {
                let _ = daemon.shutdown();
            }
        }
    }

    /// Announces this from now on, instead of what was announced.
    pub(crate) fn announce(&mut self, announcement: ServiceInfo) {
        let old = self.announcement.replace(announcement.clone());
        let Some((daemon, _)) = self.running.as_ref().filter(|_| self.brake.announces()) else { return };
        if let Some(old) = old {
            let _ = daemon.unregister(old.get_fullname());
        }
        let _ = daemon.register(announcement);
    }

    /// The next event, or `Some(None)` when there was none for a while (a minute at most); `None` once stopped.
    pub(crate) fn next(&mut self) -> Option<Option<ServiceEvent>> {
        let wait = self.look.saturating_duration_since(Instant::now());
        let event = match &self.running {
            Some((_, events)) => events.recv_timeout(wait),
            None => {
                std::thread::sleep(wait);
                Err(RecvTimeoutError::Timeout)
            }
        };
        if self.shared.stopped.load(Ordering::Acquire) {
            return None;
        }
        if matches!(event, Err(RecvTimeoutError::Disconnected)) {
            self.running = None;
        }
        let now = Instant::now();
        if now >= self.look {
            let probes = self.running.as_ref().map_or(0, |(daemon, _)| probes(daemon));
            if self.brake.look(probes, now) {
                tracing::warn!("link: the announcement on the local network {}", if self.brake.announces() { "starts anew" } else { "never settled: it rests" });
                self.restart();
            } else if self.running.is_none() {
                self.restart();
            }
            self.look = now + self.brake.next_look();
        }
        Some(event.ok())
    }
}

/// How many names the daemon probes for now.
fn probes(daemon: &ServiceDaemon) -> i64 {
    let metrics = daemon.get_metrics().ok().and_then(|m| m.recv_timeout(Duration::from_secs(2)).ok());
    metrics.and_then(|m| m.get(PROBES).copied()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_probe_that_never_ends_ends_the_announcement_for_a_while() {
        // What the daemon says each time it is asked, for two hours; how long it announced in them, and how often it began to.
        let two_hours = |mut probes: Box<dyn FnMut() -> i64>| {
            let start = Instant::now();
            let (mut brake, mut now, mut announced, mut begun) = (Brake::default(), start, Duration::ZERO, 1);
            while now < start + Duration::from_secs(2 * 3600) {
                let (was, wait) = (brake.announces(), brake.next_look());
                now += wait;
                if was {
                    announced += wait;
                }
                let changed = brake.look(if was { probes() } else { 0 }, now);
                assert_eq!(changed, was != brake.announces());
                begun += u32::from(changed && !was);
            }
            (announced, begun)
        };
        // As mdns-sd 0.21.6 answered when an address came back beside new ones (LINK.md, "Finding peers").
        let mut endless = [13, 11, 12, 11, 16, 14, 16, 10, 20, 13].into_iter().cycle();
        let (announced, begun) = two_hours(Box::new(move || endless.next().unwrap()));
        assert!(announced < Duration::from_secs(6 * 60), "{announced:?}");
        assert!(begun >= 3, "it starts anew: {begun}");
        // Addresses that change now and then, each time seen while their probe runs, end nothing.
        let mut settles = [3, 0, 2, 4, 0].into_iter().cycle();
        assert_eq!(two_hours(Box::new(move || settles.next().unwrap())).1, 1);
    }
}
