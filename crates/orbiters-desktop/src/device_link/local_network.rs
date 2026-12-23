//! A timeout, an offline computer and a firewall are not a privacy decision.
//! Ask Network.framework for the path to a verified peer's private address.
//! No application bytes are sent and no probe runs in loopback mode.
//! While macOS' question is unanswered that path says nothing, but sends already fail: `local_network_held` tells.

use super::*;
use std::ffi::{c_char, c_void, CString};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};

type Record = (orbiters_link::DeviceId, Vec<u8>, u64);

fn candidate(status: &LinkStatus, records: &[Record]) -> Option<SocketAddr> {
    records.iter().find_map(|(id, bytes, _)| {
        if !matches!(status.peers.get(id), Some(PeerPath::Unreachable | PeerPath::Relayed { .. })) {
            return None;
        }
        let record = orbiters_link::wire::LinkRecord::from_bytes(bytes)?;
        if record.device != *id.as_bytes() {
            return None;
        }
        record.direct.into_iter().find(|a| match a.ip().to_canonical() {
            std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
            std::net::IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
        })
    })
}

/// How long until the permission is asked about again: soon while it is missing, so that the answer connects at once.
fn recheck(blocked: bool) -> Duration {
    Duration::from_secs(if blocked { 2 } else { 30 })
}

pub(super) fn watch(link: &Background, records: Arc<Mutex<Vec<Record>>>, denied: Arc<AtomicBool>, wake: Wake) {
    let mut status = link.status();
    let redial = link.redial();
    link.spawn(async move {
        let mut last = None;
        let mut next = Instant::now();
        loop {
            let addr = candidate(&status.borrow_and_update(), &records.locked());
            if addr != last || Instant::now() >= next {
                let blocked = match addr {
                    Some(a) => tokio::task::spawn_blocking(move || orbiters_core::osc::local_network_held() || probe(a)).await.unwrap_or(false),
                    None => false,
                };
                if denied.swap(blocked, Ordering::Relaxed) != blocked {
                    wake(ToActor::Show);
                    if !blocked {
                        // Allowed: the dials that failed meanwhile wait up to five minutes otherwise.
                        redial();
                    }
                }
                last = addr;
                next = Instant::now() + recheck(blocked);
            }
            // A new address can arrive while status stays Unreachable.
            // Recheck the permission too, without probing on every RTT update.
            if matches!(tokio::time::timeout(next.saturating_duration_since(Instant::now()), status.changed()).await, Ok(Err(_))) {
                break;
            }
        }
    });
}

type Object = *mut c_void;
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    static _nw_parameters_configure_protocol_disable: Object;
    static _nw_parameters_configure_protocol_default_configuration: Object;
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> Object;
    fn nw_parameters_create_secure_udp(dtls: Object, udp: Object) -> Object;
    fn nw_connection_create(endpoint: Object, parameters: Object) -> Object;
    fn nw_connection_set_queue(connection: Object, queue: Object);
    fn nw_connection_start(connection: Object);
    fn nw_connection_copy_current_path(connection: Object) -> Object;
    fn nw_path_get_status(path: Object) -> u32;
    fn nw_path_get_unsatisfied_reason(path: Object) -> u32;
    fn nw_connection_cancel(connection: Object);
    fn nw_release(object: Object);
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> Object;
}

fn local_denial(status: u32, reason: u32) -> bool {
    // Network/path.h: unsatisfied, local_network_denied.
    status == 2 && reason == 3
}

fn probe(addr: SocketAddr) -> bool {
    let Ok(ip) = CString::new(addr.ip().to_string()) else { return false };
    let Ok(port) = CString::new(addr.port().to_string()) else { return false };
    // SAFETY: numeric strings live through endpoint creation. The queue and
    // system protocol blocks are borrowed. Every create/copy is released once
    // and the connection is cancelled before releasing it.
    unsafe {
        let endpoint = nw_endpoint_create_host(ip.as_ptr(), port.as_ptr());
        if endpoint.is_null() { return false; }
        let params = nw_parameters_create_secure_udp(_nw_parameters_configure_protocol_disable, _nw_parameters_configure_protocol_default_configuration);
        if params.is_null() {
            nw_release(endpoint);
            return false;
        }
        let connection = nw_connection_create(endpoint, params);
        nw_release(params);
        nw_release(endpoint);
        if connection.is_null() { return false; }
        nw_connection_set_queue(connection, dispatch_get_global_queue(0, 0));
        nw_connection_start(connection);
        let mut blocked = false;
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(50));
            let path = nw_connection_copy_current_path(connection);
            if path.is_null() { continue; }
            let status = nw_path_get_status(path);
            blocked = local_denial(status, nw_path_get_unsatisfied_reason(path));
            nw_release(path);
            if status == 1 || blocked { break; }
        }
        nw_connection_cancel(connection);
        nw_release(connection);
        blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_denied_local_path_with_no_working_connection_needs_settings() {
        let id = orbiters_link::device_id_of(&[3; 32]);
        let addr = "192.168.10.8:1234".parse().unwrap();
        let record = orbiters_link::wire::LinkRecord { device: *id.as_bytes(), direct: vec![addr], v: 1, ..Default::default() };
        let records = [(id, record.to_bytes(), 0)];
        let mut status = LinkStatus::default();
        status.peers.insert(id, PeerPath::Unreachable);
        assert_eq!(candidate(&status, &records), Some(addr));
        assert!(local_denial(2, 3));
        assert!(!local_denial(2, 0));
        assert!(!local_denial(1, 3));
        status.peers.insert(id, PeerPath::Direct { lan: true, rtt_ms: 2 });
        assert!(candidate(&status, &records).is_none());
        assert!(!probe("127.0.0.1:1234".parse().unwrap()));
        assert!(recheck(true) <= Duration::from_secs(2) && recheck(false) >= Duration::from_secs(30));
    }
}
