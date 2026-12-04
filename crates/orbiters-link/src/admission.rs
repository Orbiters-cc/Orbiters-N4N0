//! Peer admission (LINK.md, "Security"): a connection, ours or theirs, whose other end is not one of the member's approved
//! devices, or that asks for a protocol we do not speak, is closed right after the TLS handshake, before the connection
//! is handed to anything of ours: no request is read and no byte of ours is written on it. We also never dial a device
//! that is not approved. The TLS handshake itself proves the other end holds the secret key of the id it claims (iroh's
//! raw public key TLS), so "approved id" means "that device".

use crate::{wire, Counters, Peers};
use iroh::endpoint::{AfterHandshakeOutcome, BeforeConnectOutcome, Connection, EndpointHooks, VarInt};
use iroh::EndpointAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The close code a refused or removed device sees.
pub const NOT_APPROVED: VarInt = VarInt::from_u32(403);
pub const UNKNOWN_PROTOCOL: VarInt = VarInt::from_u32(404);

pub struct Admission {
    pub peers: Arc<dyn Peers>,
    pub counters: Arc<Counters>,
}

impl std::fmt::Debug for Admission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Admission")
    }
}

impl EndpointHooks for Admission {
    async fn before_connect<'a>(&'a self, remote: &'a EndpointAddr, alpn: &'a [u8]) -> BeforeConnectOutcome {
        if known(alpn) && self.peers.approved().contains(&remote.id) {
            BeforeConnectOutcome::Accept
        } else {
            BeforeConnectOutcome::Reject
        }
    }

    async fn after_handshake<'a>(&'a self, conn: &'a Connection) -> AfterHandshakeOutcome {
        let (code, reason): (VarInt, &[u8]) = if !known(conn.alpn()) {
            (UNKNOWN_PROTOCOL, b"unknown protocol")
        } else if !self.peers.approved().contains(&conn.remote_id()) {
            (NOT_APPROVED, b"not approved")
        } else {
            return AfterHandshakeOutcome::Accept;
        };
        self.counters.handshakes_refused.fetch_add(1, Ordering::Relaxed);
        AfterHandshakeOutcome::Reject { error_code: code, reason: reason.to_vec() }
    }
}

fn known(alpn: &[u8]) -> bool {
    alpn == wire::ALPN_RPC || alpn == wire::ALPN_BLOBS
}
