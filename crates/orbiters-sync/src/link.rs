//! Where stream L's link finds the member's other devices without any third party's discovery service: each device publishes its
//! current addressing info (opaque bytes of `orbiters-link`, encrypted like every item) as the mailbox item `link/<device id>`,
//! written by that device only, kept 7 days, and gone (a tombstone) when the device is removed.

use crate::api::Transport;
use crate::ids::DeviceId;
use crate::replica::Replica;

/// Publishes this device's addressing info.
pub fn publish<T: Transport>(replica: &mut Replica<T>, payload: &[u8], now_ms: u64) -> anyhow::Result<()> {
    replica.publish_link(payload, now_ms)
}

/// Every other device's addressing info as last caught up: (device, bytes, Unix ms it was published).
pub fn read_all<T: Transport>(replica: &Replica<T>) -> Vec<(DeviceId, Vec<u8>, u64)> {
    replica.links()
}
