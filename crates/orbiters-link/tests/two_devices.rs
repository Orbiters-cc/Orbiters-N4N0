//! Two devices of one member, each the real link, over loopback.

mod common;

use bytes::Bytes;
use common::*;
use orbiters_link::memory::MemoryBoard;
use orbiters_link::wire::{self, Kind, LinkRecord};
use orbiters_link::{BlobError, FetchReason, Handlers, LinkError, PeerPath, Reply};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn echo() -> Handlers {
    Handlers::new().on_request(wire::PICTURE_INDEX, |_from, body: Bytes| async move { Ok(body) })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_devices_find_each_other_through_the_mailbox_and_talk() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], echo(), Setup::default()).await;
    let b = device(2, &board, &[1], echo(), Setup::default()).await;
    published(&board, b.id()).await;

    // What a device publishes: its own key and its addresses, nothing else.
    let record = LinkRecord::from_bytes(&board.payload(&b.id()).unwrap()).unwrap();
    assert_eq!(record.device, *b.id().as_bytes());
    assert!(!record.direct.is_empty() && record.direct.iter().all(|a| a.ip().is_loopback()), "{record:?}");
    assert_eq!(record.relay, None);

    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    assert_eq!(a.link.call(b.id(), wire::PICTURE_INDEX, b"page 1").await.unwrap(), Reply::Ok(Bytes::from_static(b"page 1")));
    let Reply::Ok(hello) = a.link.call(b.id(), wire::HELLO, &[]).await.unwrap() else { panic!() };
    let hello: wire::Hello = postcard::from_bytes(&hello).unwrap();
    assert!(hello.kinds.contains(&wire::PICTURE_INDEX.id) && !hello.kinds.contains(&wire::SESSION_ASK.id), "{hello:?}");

    // A kind this side knows and does not handle, and one nobody knows (a newer app): ignored, never an error.
    assert_eq!(a.link.call(b.id(), wire::SESSION_ASK, b"?").await.unwrap(), Reply::Ignored);
    let newer = Kind { id: 0x7777, name: "from a newer app", max_request: 100, max_reply: 100, owner: "future", idempotent: false, direct_only: false };
    assert_eq!(a.link.call(b.id(), newer, b"hello from the future").await.unwrap(), Reply::Ignored);
    a.link.notify(b.id(), newer, b"an event of a newer app").await.unwrap();

    // Both directions on the same footing: b asks a.
    assert_eq!(b.link.call(a.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    // Over the limit of its kind: refused before anything is sent.
    assert!(matches!(a.link.call(b.id(), wire::PING, &[0; 65]).await, Err(LinkError::TooLarge)));
    // Loopback is a direct path.
    let mut status = a.link.status();
    let path = tokio::time::timeout(Duration::from_secs(5), status.wait_for(|s| matches!(s.peers.get(&b.id()), Some(PeerPath::Direct { .. }))))
        .await
        .expect("a direct path")
        .unwrap()
        .peers[&b.id()];
    assert!(matches!(path, PeerPath::Direct { .. }));
    a.link.shutdown().await;
    b.link.shutdown().await;
}

/// Two devices often have several paths between them at first (here IPv4 and IPv6 loopback), and iroh closes the spare ones moments after
/// the connection is made. A request and its reply sent just then go on over the path that stays: none waits its whole time (20 s), and none
/// is carried out twice (a kind that must not be).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_sent_while_the_spare_paths_close_arrives() {
    const { assert!(!wire::RECONSTRUCT.idempotent && wire::RECONSTRUCT.direct_only) };
    static CARRIED_OUT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    fn slow() -> Handlers {
        Handlers::new().on_request(wire::RECONSTRUCT, |_from, body: Bytes| async move {
            CARRIED_OUT.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(u64::from(body[0]) * 7 % 50)).await;
            Ok(Bytes::from(vec![body[0]; 20_000]))
        })
    }
    let pairs: Vec<_> = (0..12u8).map(|pair| tokio::spawn(async move {
        let board = MemoryBoard::new();
        let a = std::sync::Arc::new(device(pair * 2 + 1, &board, &[pair * 2 + 2], slow(), Setup::default()).await);
        let b = std::sync::Arc::new(device(pair * 2 + 2, &board, &[pair * 2 + 1], slow(), Setup::default()).await);
        published(&board, a.id()).await;
        published(&board, b.id()).await;
        let calls: Vec<_> = (0..60u8).map(|i| {
            let (from, to) = if i % 2 == 0 { (a.clone(), b.id()) } else { (b.clone(), a.id()) };
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(u64::from(i) * 8)).await;
                // One side dials: of two connections made at once one is given up, and what a kind like this one asked on it is an error.
                while i % 2 == 1 && from.link.connections(to) == 0 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                let start = std::time::Instant::now();
                let reply = from.link.call(to, wire::RECONSTRUCT, &[i]).await;
                assert_eq!(reply.unwrap(), Reply::Ok(Bytes::from(vec![i; 20_000])));
                start.elapsed()
            })
        }).collect();
        let mut longest = Duration::ZERO;
        for call in calls {
            longest = longest.max(call.await.unwrap());
        }
        std::sync::Arc::into_inner(a).unwrap().link.shutdown().await;
        std::sync::Arc::into_inner(b).unwrap().link.shutdown().await;
        longest
    })).collect();
    let mut longest = Vec::new();
    for pair in pairs {
        longest.push(pair.await.unwrap());
    }
    println!("the longest call of each pair: {longest:?}");
    assert!(longest.iter().all(|l| *l < Duration::from_secs(15)), "{longest:?}");
    assert_eq!(CARRIED_OUT.load(Ordering::SeqCst), 12 * 60);
}

/// An older app answers a request it does not know at its head and reads no more, while this device still sends the rest: the answer is
/// what counts. (With a long body always so, with a short one now and then: the older device was "offline" then, not "older".)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_given_before_the_whole_request_was_read_is_heard() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], echo(), Setup::default()).await;
    let b = device(2, &board, &[1], echo(), Setup::default()).await;
    published(&board, b.id()).await;
    let newer = Kind { id: 0x7777, name: "from a newer app", max_request: 32 << 20, max_reply: 100, owner: "future", idempotent: false, direct_only: false };
    for bytes in [32 << 20, 1] {
        assert_eq!(a.link.call(b.id(), newer, &vec![7; bytes]).await.unwrap(), Reply::Ignored);
    }
    a.link.shutdown().await;
    b.link.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn events_arrive_once_and_an_unknown_one_is_dropped() {
    let board = MemoryBoard::new();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let handlers = Handlers::new().on_event(wire::HOST_EVENTS, move |from, body: Bytes| {
        let tx = tx.clone();
        async move {
            let _ = tx.send((from, body));
        }
    });
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], handlers, Setup::default()).await;
    published(&board, b.id()).await;
    a.link.notify(b.id(), wire::HOST_EVENTS, b"friend online").await.unwrap();
    let (from, body) = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap();
    assert_eq!((from, &body[..]), (a.id(), &b"friend online"[..]));
    assert!(tokio::time::timeout(Duration::from_millis(300), rx.recv()).await.is_err(), "once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_that_is_not_approved_is_refused_at_the_handshake() {
    let board = MemoryBoard::new();
    let b = device(2, &board, &[1], echo(), Setup::default()).await;
    // c is another member's device, or one removed: it approves b, but b does not approve it.
    let c = device(3, &board, &[2], echo(), Setup::default()).await;
    published(&board, b.id()).await;
    c.link.add_address(b.link.addr());
    let refused = c.link.call(b.id(), wire::PING, &[]).await;
    assert!(refused.is_err(), "{refused:?}");
    let counters = b.link.counters();
    assert!(counters.handshakes_refused.load(Ordering::Relaxed) >= 1);
    assert_eq!(counters.requests_served.load(Ordering::Relaxed), 0, "no request of c was read");
    // And a device never dials one it does not approve.
    assert!(matches!(b.link.call(c.id(), wire::PING, &[]).await, Err(LinkError::NotApproved)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_removed_while_connected_is_cut_off() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], echo(), Setup::default()).await;
    let b = device(2, &board, &[1], echo(), Setup::default()).await;
    published(&board, b.id()).await;
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));

    // Removed from b's list, before b is even told: the next request on the open connection is refused.
    b.peers.remove(&a.id());
    let after = a.link.call(b.id(), wire::PING, &[]).await;
    assert!(matches!(after, Ok(Reply::NotApproved) | Err(_)), "{after:?}");
    // Told: the connection is closed and stays so.
    b.link.peers_changed();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let again = a.link.call(b.id(), wire::PING, &[]).await;
    assert!(matches!(again, Err(_) | Ok(Reply::NotApproved)), "{again:?}");
    assert!(b.link.status().borrow().peers.get(&a.id()).is_none_or(|p| *p == PeerPath::Offline));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blob_arrives_whole_verified_and_only_in_the_blob_folder() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    published(&board, b.id()).await;
    let (file, hash) = random_file(b.dir.path(), "picture.png", 5 << 20, 7);
    b.source.add(file.clone()).unwrap();

    let got = a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await.unwrap();
    assert_eq!(got, a.blobs().join(hash.iter().map(|x| format!("{x:02x}")).collect::<String>()));
    assert_eq!(std::fs::read(&got).unwrap(), std::fs::read(&file).unwrap());
    assert_eq!(std::fs::read_dir(a.blobs().join("partial")).unwrap().count(), 0, "nothing left part way");
    // Already here: not fetched again.
    let before = a.link.counters().blob_bytes_received.load(Ordering::Relaxed);
    assert_eq!(a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await.unwrap(), got);
    assert_eq!(a.link.counters().blob_bytes_received.load(Ordering::Relaxed), before);

    // What b does not have.
    assert!(matches!(a.link.fetch_blob(b.id(), [9; 32], FetchReason::Asked).await, Err(BlobError::NotFound)));
    // A file that is not what its hash says (changed since it was indexed): dropped, nothing kept.
    let (other, _) = random_file(b.dir.path(), "changed.png", 300_000, 8);
    b.source.add_as([5; 32], other);
    assert!(matches!(a.link.fetch_blob(b.id(), [5; 32], FetchReason::Asked).await, Err(BlobError::Corrupt)));
    assert!(!a.blobs().join("05".repeat(32)).exists());
    assert_eq!(std::fs::read_dir(a.blobs().join("partial")).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_metered_network_waits_for_background_fetches_only() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    published(&board, b.id()).await;
    let (file, hash) = random_file(b.dir.path(), "thumb.jpg", 40_000, 3);
    b.source.add(file).unwrap();
    a.cost.0.store(true, Ordering::Relaxed);
    assert!(matches!(a.link.fetch_blob(b.id(), hash, FetchReason::Background).await, Err(BlobError::Metered)));
    assert_eq!(b.link.counters().blob_bytes_sent.load(Ordering::Relaxed), 0);
    assert!(a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_computer_in_a_game_sends_gently() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    published(&board, b.id()).await;
    b.source.playing.store(true, Ordering::Relaxed);
    let (file, hash) = random_file(b.dir.path(), "long.mp4", 30 << 20, 6);
    b.source.add(file).unwrap();
    let start = std::time::Instant::now();
    a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await.unwrap();
    // A second's worth goes at once, the rest at 10 MiB/s.
    assert!(start.elapsed() > Duration::from_millis(1900), "{:?}", start.elapsed());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_connection_resumes_where_it_stopped() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    // b sends at 4 MB/s, so the transfer is still running when the connection drops.
    let b = device(2, &board, &[1], Handlers::new(), Setup { upload_bytes_per_sec: Some(4 << 20), ..Setup::default() }).await;
    published(&board, b.id()).await;
    let (file, hash) = random_file(b.dir.path(), "capture.ply", 12 << 20, 4);
    b.source.add(file.clone()).unwrap();
    let received = a.link.counters();
    let fetching = a.link.fetch_blob(b.id(), hash, FetchReason::Asked);
    let drop_part_way = async {
        while received.blob_bytes_received.load(Ordering::Relaxed) < (3 << 20) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        a.link.disconnect(b.id());
    };
    let (first, ()) = tokio::join!(fetching, drop_part_way);
    assert!(matches!(first, Err(BlobError::Interrupted)), "{first:?}");
    let kept = std::fs::metadata(a.blobs().join("partial").join(format!("{}.part", hash.iter().map(|x| format!("{x:02x}")).collect::<String>())))
        .unwrap()
        .len();
    assert!(kept >= 3 << 20, "{kept}");
    // b's side of the dropped transfer stops too (its writes fail): then its count is still.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let sent_before = b.link.counters().blob_bytes_sent.load(Ordering::Relaxed);
    let got = a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await.unwrap();
    assert_eq!(std::fs::read(&got).unwrap(), std::fs::read(&file).unwrap());
    let resent = b.link.counters().blob_bytes_sent.load(Ordering::Relaxed) - sent_before;
    assert_eq!(resent, (12 << 20) - kept, "only what was missing is sent again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blob_that_would_fill_the_disk_is_not_written() {
    let board = MemoryBoard::new();
    let mut setup = Setup::default();
    setup.free_space = Some(std::sync::Arc::new(|_: &std::path::Path| Some(orbiters_link::DISK_MARGIN + 1000)));
    let a = device(1, &board, &[2], Handlers::new(), setup).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    published(&board, b.id()).await;
    let (file, hash) = random_file(b.dir.path(), "big.png", 2000, 2);
    b.source.add(file).unwrap();
    let r = a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await;
    assert!(matches!(r, Err(BlobError::NoSpace { needed: 2000 })), "{r:?}");
    assert_eq!(std::fs::read_dir(a.blobs().join("partial")).unwrap().count(), 0, "nothing written");
}
