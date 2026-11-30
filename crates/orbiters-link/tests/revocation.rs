//! Review 1130, B13: a removed device must lose every connection, including one the link no longer tracks as "the"
//! connection to it. Before the fix, a second connection from the same device displaced the first in the link's map,
//! and the removal closed only the second: a blob already streaming on the first went on to the removed device.

mod common;

use common::*;
use orbiters_link::memory::MemoryBoard;
use orbiters_link::{wire, FetchReason, Handlers};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_device_loses_a_transfer_on_a_displaced_connection() {
    let board = MemoryBoard::new();
    let receiver = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    // The sender sends at 2 MB/s, so the transfer is still running when the device is removed.
    let sender = device(2, &board, &[1], Handlers::new(), Setup { upload_bytes_per_sec: Some(2 << 20), ..Setup::default() }).await;
    published(&board, sender.id()).await;
    let (file, hash) = random_file(sender.dir.path(), "picture.png", 12 << 20, 9);
    sender.source.add(file).unwrap();

    let received = receiver.link.counters();
    let sent = sender.link.counters();
    let fetch = receiver.link.fetch_blob(sender.id(), hash, FetchReason::Asked);
    let attack = async {
        while received.blob_bytes_received.load(Ordering::Relaxed) < (1 << 20) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // A second blob connection from the same device: the sender adopts it beside (or instead of) the first.
        let second = receiver.link.endpoint_for_tests().connect(sender.id(), wire::ALPN_BLOBS).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        // The device is removed while the transfer runs.
        sender.peers.remove(&receiver.id());
        sender.link.peers_changed();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let at_removal = sent.blob_bytes_sent.load(Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let after = sent.blob_bytes_sent.load(Ordering::Relaxed) - at_removal;
        drop(second);
        after
    };
    let (result, sent_after_removal) = tokio::join!(fetch, attack);
    assert_eq!(sent_after_removal, 0, "blob bytes sent to a removed device");
    assert!(result.is_err(), "the transfer to a removed device completed: {result:?}");
}
