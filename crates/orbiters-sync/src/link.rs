//! Where stream L's link finds the member's other devices without a third party's discovery service: each device publishes its
//! addressing info (opaque bytes of `orbiters-link`, encrypted and signed like every item) as the item `link` about itself; a
//! device reads those of the devices of its verified roster only.

use crate::engine::Engine;
use crate::ids::{b64u, from_b64u, DeviceId};
use crate::server::Fail;
use serde_json::json;

/// Seven days, refreshed by the publisher before.
pub const LINK_TTL_MS: u64 = 7 * 24 * 3600 * 1000;

/// Queues this device's addressing info (sent at the next flush).
pub fn publish(engine: &mut Engine, payload: &[u8], now: u64) -> Result<(), Fail> {
    let me = engine.id().to_string();
    engine.write(&format!("link:{me}:{now}"), "link", &me, json!({ "payload": b64u(payload), "at": now }), false, LINK_TTL_MS, now)
}

/// Every other member's addressing info: (device, bytes, Unix ms it was published).
pub fn read_all(engine: &Engine) -> Vec<(DeviceId, Vec<u8>, u64)> {
    let roster = engine.roster();
    engine
        .records("link")
        .into_iter()
        .filter_map(|r| {
            let device: DeviceId = r.source.parse().ok()?;
            let payload = from_b64u(r.body["payload"].as_str()?).ok()?;
            (device != engine.id() && roster.contains(&device)).then_some((device, payload, r.body["at"].as_u64().unwrap_or(0)))
        })
        .collect()
}
