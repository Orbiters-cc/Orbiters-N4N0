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
    // A random operation id: nothing about the item travels in clear (B6).
    engine.write(&Engine::op_id(), "link", &me, json!({ "payload": b64u(payload) }), false, LINK_TTL_MS, now)
}

/// Every other member's addressing info: (device, bytes, when it was published by the server's clock: its life's start, never
/// the writer's own clock, A16). Only what a device published about itself (its record's writer is the device it names: S03),
/// from the devices of the verified roster.
pub fn read_all(engine: &Engine) -> Vec<(DeviceId, Vec<u8>, u64)> {
    let roster = engine.roster();
    engine
        .st
        .slots
        .iter()
        .filter(|(k, _)| k.starts_with("link/"))
        .filter_map(|(_, slot)| {
            let r = slot.record.as_ref()?;
            let device: DeviceId = r.source.parse().ok()?;
            let payload = from_b64u(r.body["payload"].as_str()?).ok()?;
            (device != engine.id() && roster.contains(&device) && slot.writer == Some(device)).then_some((device, payload, slot.expires_at.saturating_sub(LINK_TTL_MS)))
        })
        .collect()
}
