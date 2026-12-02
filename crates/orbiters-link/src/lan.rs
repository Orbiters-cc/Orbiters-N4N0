//! Finding the member's devices on the local network (LINK.md, "Finding peers"): mDNS with the `mdns-sd` the app
//! already has (iroh 1.5 has no local discovery of its own; n0's `iroh-mdns-address-lookup` would add a second mDNS
//! stack and announce the endpoint id in the clear).
//!
//! A device announces `_orbiters-link._udp` with one TXT value `t`: BLAKE3 keyed with the LAN key (derived from the
//! account sync key, so only the member's devices have it) over its id and the day. Anyone else on the network sees a
//! random-looking tag that changes every day and says nothing about who or which account; the member's devices compute
//! the tag of each approved device for yesterday, today and tomorrow and know it at once. A match only adds an address
//! to try: the connection is then authenticated by the device key and admitted by [`crate::admission`] as any other.

use crate::{now_ms, Inner};
use iroh::{EndpointAddr, TransportAddr};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use zeroize::Zeroizing;

const SERVICE: &str = "_orbiters-link._udp.local.";

pub(crate) struct Lan {
    key: Zeroizing<[u8; 32]>,
    announce: bool,
    daemon: mdns_sd::ServiceDaemon,
    stop: Arc<AtomicBool>,
}

fn day() -> u32 {
    (now_ms() / 86_400_000) as u32
}

pub(crate) fn tag(key: &[u8; 32], id: &[u8; 32], day: u32) -> String {
    let mut h = blake3::Hasher::new_keyed(key);
    h.update(b"orbiters-link/lan/1\0");
    h.update(id);
    h.update(&day.to_be_bytes());
    h.finalize().as_bytes()[..16].iter().map(|b| format!("{b:02x}")).collect()
}

fn announcement(key: &[u8; 32], id: &[u8; 32], day: u32, port: u16) -> Option<mdns_sd::ServiceInfo> {
    let t = tag(key, id, day);
    // The instance and host names carry nothing of the computer's own name.
    let name = &t[..12];
    let info = mdns_sd::ServiceInfo::new(SERVICE, name, &format!("{name}.local."), "", port, &[("v", "1"), ("t", t.as_str())][..]).ok()?;
    Some(info.enable_addr_auto())
}

impl Lan {
    pub(crate) fn key(&self) -> [u8; 32] {
        *self.key
    }

    pub(crate) fn announces(&self) -> bool {
        self.announce
    }

    /// `announce`: false on an outbound-only device, which only looks for the others.
    pub(crate) fn start(inner: Weak<Inner>, key: [u8; 32], announce: bool) -> Option<Lan> {
        let i = inner.upgrade()?;
        let port = i.endpoint.bound_sockets().into_iter().find(|a| a.is_ipv4() && !a.ip().is_loopback()).map(|a| a.port())?;
        let me = *i.endpoint.id().as_bytes();
        drop(i);
        let daemon = mdns_sd::ServiceDaemon::new().ok()?;
        let mut announced = day();
        let mut fullname = announcement(&key, &me, announced, port).filter(|_| announce).and_then(|a| {
            let name = a.get_fullname().to_string();
            daemon.register(a).ok().map(|()| name)
        });
        let events = daemon.browse(SERVICE).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_daemon, thread_stop, thread_key) = (daemon.clone(), stop.clone(), Zeroizing::new(key));
        std::thread::Builder::new()
            .name("link-lan".into())
            .spawn(move || {
                // Wakes for announcements, and every ten minutes to change the day's tag: never a busy loop.
                while !thread_stop.load(Ordering::Relaxed) {
                    let event = events.recv_timeout(Duration::from_secs(600));
                    if thread_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if announce && day() != announced {
                        announced = day();
                        if let Some(old) = fullname.take() {
                            let _ = thread_daemon.unregister(&old);
                        }
                        fullname = announcement(&thread_key, &me, announced, port).and_then(|a| {
                            let name = a.get_fullname().to_string();
                            thread_daemon.register(a).ok().map(|()| name)
                        });
                    }
                    match event {
                        Ok(mdns_sd::ServiceEvent::ServiceResolved(info)) => {
                            let Some(t) = info.get_property_val_str("t").map(str::to_owned) else { continue };
                            let Some(inner) = inner.upgrade() else { break };
                            let today = day();
                            let found = inner.peers.approved().into_iter().find(|p| {
                                p.as_bytes() != &me && [today.wrapping_sub(1), today, today + 1].iter().any(|d| tag(&thread_key, p.as_bytes(), *d) == t)
                            });
                            if let Some(peer) = found {
                                inner.on_lan.lock().unwrap_or_else(|e| e.into_inner()).insert(peer, std::time::Instant::now());
                                let port = info.get_port();
                                let addrs: Vec<TransportAddr> = info
                                    .get_addresses_v4()
                                    .into_iter()
                                    .map(|ip| TransportAddr::Ip(SocketAddr::new(IpAddr::V4(ip), port)))
                                    .collect();
                                if !addrs.is_empty() {
                                    inner.lookup.add_endpoint_info(EndpointAddr::from_parts(peer, addrs));
                                }
                            }
                        }
                        Ok(_) | Err(mdns_sd::RecvTimeoutError::Timeout) => {}
                        Err(_) => break, // the daemon stopped
                    }
                }
            })
            .ok()?;
        Some(Lan { key: Zeroizing::new(key), announce, daemon, stop })
    }
}

impl Drop for Lan {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_depends_on_the_key_the_device_and_the_day() {
        let (k, a, b) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        let t = tag(&k, &a, 100);
        assert_eq!(t.len(), 32);
        assert_eq!(t, tag(&k, &a, 100));
        assert_ne!(t, tag(&k, &a, 101));
        assert_ne!(t, tag(&k, &b, 100));
        assert_ne!(t, tag(&[9u8; 32], &a, 100));
    }
}
