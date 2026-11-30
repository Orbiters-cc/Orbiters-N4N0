//! The rule of the blobs protocol, proven on a connection that can only ever be relayed: two devices with no IP socket at
//! all, joined through a relay server running in this test. RPC works over it; a blob request is answered "not direct"
//! and not one byte of the blob is written, and what the relay carried stays far below the blob's size.

mod common;

use bytes::Bytes;
use common::*;
use iroh::{EndpointAddr, TransportAddr};
use orbiters_link::memory::MemoryBoard;
use orbiters_link::wire::{self, BlobStatus};
use orbiters_link::{Bind, BlobError, FetchReason, Handlers, RelayPolicy, Reply};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relayed_connection_carries_rpc_and_not_one_blob_byte() {
    let (map, url, relay) = iroh::test_utils::run_relay_server().await.unwrap();
    let setup = || Setup { bind: Bind::RelayOnlyForTests, relay: RelayPolicy::Test(map.clone()), ..Setup::default() };
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), setup()).await;
    let b = device(2, &board, &[1], Handlers::new(), setup()).await;
    a.link.endpoint_for_tests().online().await;
    b.link.endpoint_for_tests().online().await;
    a.link.add_address(EndpointAddr::from_parts(b.id(), [TransportAddr::Relay(url.clone())]));
    let (file, hash) = random_file(b.dir.path(), "picture.png", 4 << 20, 1);
    b.source.add(file).unwrap();

    // Small RPC may use the relay.
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    let relayed_before = relay.metrics().server.bytes_sent.get();

    // The receiver's own check: no direct path, no request.
    assert!(matches!(a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await, Err(BlobError::NotDirect)));

    // The sender's check, asked directly as a peer that skipped its own: the answer is "not direct", then the end.
    let conn = a.link.endpoint_for_tests().connect(b.id(), wire::ALPN_BLOBS).await.unwrap();
    let (mut send, mut recv) = conn.open_bi().await.unwrap();
    send.write_all(&wire::blob_request(&hash, 0)).await.unwrap();
    send.finish().unwrap();
    let all = tokio::time::timeout(Duration::from_secs(10), recv.read_to_end(1 << 30)).await.unwrap().unwrap();
    assert_eq!(all.len(), wire::BLOB_REPLY, "only the answer's head");
    assert_eq!(BlobStatus::from_u8(all[1]), Some(BlobStatus::NotDirect));
    assert!(conn.paths().iter().all(|p| p.is_relay()), "the connection was relayed throughout");

    assert_eq!(b.link.counters().blob_bytes_sent.load(Ordering::Relaxed), 0);
    assert_eq!(a.link.counters().blob_bytes_received.load(Ordering::Relaxed), 0);
    let relayed = relay.metrics().server.bytes_sent.get() - relayed_before;
    assert!(relayed < 64 * 1024, "the relay carried {relayed} bytes for a 4 MB blob");
}
