//! Review 1130 (REVIEW-F-L.md), the link's findings: one connection per device and protocol, budgets against an
//! approved device that misbehaves, disk space shared between downloads, outbound-only devices, the address record's
//! refresh and relays. (B13 is `revocation.rs`.)

mod common;

use bytes::Bytes;
use common::*;
use orbiters_link::memory::MemoryBoard;
use orbiters_link::wire::{self, LinkRecord};
use orbiters_link::{BlobError, FetchReason, Handlers, Inbound, LinkError, Limits, Reply, Signalling};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The known gap of round 1: two devices dialling each other at once kept both connections.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_devices_dialling_each_other_keep_one_connection() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    published(&board, b.id()).await;
    published(&board, a.id()).await;
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    // b dials too, as if it had not seen a's connection yet; then a dials again, as after losing its own.
    b.link.dial_again_for_tests(a.id(), wire::ALPN_RPC).await.unwrap();
    a.link.dial_again_for_tests(b.id(), wire::ALPN_RPC).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(a.link.connections(b.id()), 1);
    assert_eq!(b.link.connections(a.id()), 1);
    let superseded = a.link.counters().connections_superseded.load(Ordering::Relaxed) + b.link.counters().connections_superseded.load(Ordering::Relaxed);
    assert!(superseded >= 2, "{superseded}");
    // Both still talk, on the one connection left.
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    assert_eq!(b.link.call(a.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    assert_eq!(a.link.connections(b.id()), 1);
}

/// S05 and the per-device rate limit: an approved device asking too fast gets Busy, and later is served again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_asking_too_fast_is_told_busy() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let limits = Limits { requests_per_sec: 20, request_burst: 20, ..Limits::default() };
    let b = device(2, &board, &[1], Handlers::new(), Setup { limits: Some(limits), ..Setup::default() }).await;
    published(&board, b.id()).await;
    let mut busy = 0;
    for _ in 0..60 {
        if a.link.call(b.id(), wire::PING, &[]).await.unwrap() == Reply::Busy {
            busy += 1;
        }
    }
    assert!(busy >= 30, "{busy} of 60 refused");
    assert!(b.link.counters().requests_limited.load(Ordering::Relaxed) >= 30);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
}

/// S05: a device that asks for a blob and stops reading held the only upload slot for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_that_stops_reading_gives_its_upload_slot_back() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let limits = Limits { uploads: 1, stall_timeout: Duration::from_secs(1), requests_per_sec: 1000, request_burst: 1000, ..Limits::default() };
    let b = device(2, &board, &[1], Handlers::new(), Setup { limits: Some(limits), ..Setup::default() }).await;
    published(&board, b.id()).await;
    let (big, big_hash) = random_file(b.dir.path(), "big.ply", 64 << 20, 1);
    let (small, small_hash) = random_file(b.dir.path(), "small.png", 100_000, 2);
    b.source.add(big).unwrap();
    b.source.add(small).unwrap();
    // A raw request whose reader never reads past the head.
    a.link.add_address(b.link.addr());
    let conn = a.link.endpoint_for_tests().connect(b.id(), wire::ALPN_BLOBS).await.unwrap();
    let (mut send, mut recv) = conn.open_bi().await.unwrap();
    send.write_all(&wire::blob_request(&big_hash, 0)).await.unwrap();
    send.finish().unwrap();
    let mut head = [0u8; wire::BLOB_REPLY];
    recv.read_exact(&mut head).await.unwrap();
    // Within the stall deadline and a little, the slot is free again for an honest request.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(b.link.counters().uploads_stalled.load(Ordering::Relaxed) >= 1);
    let got = a.link.fetch_blob(b.id(), small_hash, FetchReason::Asked).await;
    assert!(got.is_ok(), "{got:?}");
    drop(recv);
}

/// S05: two downloads at once counted the same free space; the second must see the first's reservation.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_downloads_do_not_count_the_same_free_space() {
    let board = MemoryBoard::new();
    let free = orbiters_link::DISK_MARGIN + (5 << 20);
    let setup = Setup { free_space: Some(std::sync::Arc::new(move |_: &std::path::Path| Some(free))), ..Setup::default() };
    let a = device(1, &board, &[2], Handlers::new(), setup).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup { upload_bytes_per_sec: Some(1 << 20), ..Setup::default() }).await;
    published(&board, b.id()).await;
    let (one, one_hash) = random_file(b.dir.path(), "one.png", 3 << 20, 3);
    let (two, two_hash) = random_file(b.dir.path(), "two.png", 3 << 20, 4);
    b.source.add(one).unwrap();
    b.source.add(two).unwrap();
    let counters = a.link.counters();
    let first = a.link.fetch_blob(b.id(), one_hash, FetchReason::Asked);
    let second = async {
        while counters.blob_bytes_received.load(Ordering::Relaxed) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        a.link.fetch_blob(b.id(), two_hash, FetchReason::Asked).await
    };
    let (first, second) = tokio::join!(first, second);
    assert!(first.is_ok(), "{first:?}");
    assert!(matches!(second, Err(BlobError::NoSpace { .. })), "{second:?}");
}

/// The firewall blocks incoming connections: the device says so, the others do not dial it, and it still calls them
/// (after which they can answer and ask on that connection).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_outbound_only_device_calls_out_and_is_not_dialled() {
    let board = MemoryBoard::new();
    let quick = || Some(Limits { reverse_wait: Duration::from_millis(300), requests_per_sec: 1000, request_burst: 1000, ..Limits::default() });
    let a = device(1, &board, &[2], Handlers::new(), Setup { inbound: Some(Inbound::Blocked), limits: quick(), ..Setup::default() }).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup { limits: quick(), ..Setup::default() }).await;
    assert_eq!(a.link.status().borrow().inbound, Inbound::Blocked);
    published(&board, a.id()).await;
    published(&board, b.id()).await;
    let record = LinkRecord::from_bytes(&board.payload(&a.id()).unwrap()).unwrap();
    assert!(record.outbound_only);
    // b knows a only calls out: it does not dial in vain, it asks a (through the mailbox) to call; nobody answers here.
    assert!(matches!(b.link.call(a.id(), wire::PING, &[]).await, Err(LinkError::OutboundOnly)));
    assert_eq!(board.dials.lock().unwrap().last().map(|d| (d.0, d.1)), Some((b.id(), a.id())));
    assert!(b.link.status().borrow().outbound_only_peers.contains(&a.id()));
    // a calls b; then b can ask a on that connection.
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    assert_eq!(b.link.call(a.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
}

/// S06: the record is published again before the mailbox item expires, with no address change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_address_is_published_again_before_it_expires() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup { refresh: Some(Duration::from_millis(250)), ..Setup::default() }).await;
    published(&board, a.id()).await;
    let first = board.publishes.load(Ordering::Relaxed);
    let again = async {
        while board.publishes.load(Ordering::Relaxed) < first + 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), again).await.expect("refreshed");
}

/// S06: a relay named in another device's record is used only when it is one of this device's own relays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relay_from_a_record_is_used_only_when_configured_here() {
    let board = MemoryBoard::new();
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    let record = LinkRecord {
        v: 1,
        device: *id_of(1).as_bytes(),
        direct: vec!["127.0.0.1:9".parse().unwrap()],
        relay: Some("https://relay.elsewhere.example./".into()),
        at_ms: 1,
        outbound_only: false,
    };
    board.device(id_of(1)).publish(&record.to_bytes()).unwrap();
    b.link.signalling_changed().await;
    let known = b.link.addresses_for_tests(id_of(1)).expect("the direct address is known");
    assert!(known.contains("127.0.0.1:9"), "{known}");
    assert!(!known.contains("elsewhere"), "{known}");
}

/// S04: the partial folder replaced by a junction (which any program of this user can make, no privilege needed):
/// nothing is written through it.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_junction_in_the_blob_folder_is_not_written_through() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    published(&board, b.id()).await;
    let (file, hash) = random_file(b.dir.path(), "picture.png", 200_000, 5);
    b.source.add(file).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let partial = a.blobs().join("partial");
    std::fs::remove_dir(&partial).unwrap();
    let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&partial).arg(elsewhere.path()).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let r = a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await;
    assert!(matches!(r, Err(BlobError::Io(_))), "{r:?}");
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0, "nothing written through the junction");
    let _ = std::fs::remove_dir(&partial);
}

/// VERIFY-F-L "Link": a device that can only call out is asked to call back, through the mailbox when nothing is open, and
/// over its RPC connection for another protocol; a blob then comes over the connection it made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_outbound_only_device_calls_back_when_asked_and_serves_a_blob() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup { inbound: Some(Inbound::Blocked), ..Setup::default() }).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup::default()).await;
    published(&board, a.id()).await;
    published(&board, b.id()).await;
    b.link.signalling_changed().await;
    let (file, hash) = random_file(a.dir.path(), "picture.png", 2 << 20, 6);
    a.source.add(file.clone()).unwrap();
    // The mailbox carries b's request to a, which dials back (what the desktop's actor does with the `dial` item).
    let deliver = async {
        loop {
            let asked = board.dials.lock().unwrap().pop();
            if let Some((from, to, alpn)) = asked {
                assert_eq!(to, a.id());
                a.link.dial_back(from, alpn);
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let (reply, ()) = tokio::join!(b.link.call(a.id(), wire::PING, &[]), deliver);
    assert_eq!(reply.unwrap(), Reply::Ok(Bytes::new()));
    // A blob: asked over that RPC connection, no mailbox needed.
    let dials_before = board.dials.lock().unwrap().len();
    let got = b.link.fetch_blob(a.id(), hash, FetchReason::Asked).await.unwrap();
    assert_eq!(std::fs::read(got).unwrap(), std::fs::read(file).unwrap());
    assert_eq!(board.dials.lock().unwrap().len(), dials_before, "asked on the open RPC connection");
}

/// Two devices that can only call out: no direct connection is possible, said as such (for the UI), nothing waited for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_outbound_only_devices_are_told_it_is_not_possible() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], Handlers::new(), Setup { inbound: Some(Inbound::Blocked), ..Setup::default() }).await;
    let b = device(2, &board, &[1], Handlers::new(), Setup { inbound: Some(Inbound::Blocked), ..Setup::default() }).await;
    published(&board, a.id()).await;
    published(&board, b.id()).await;
    b.link.signalling_changed().await;
    let t = std::time::Instant::now();
    assert!(matches!(b.link.call(a.id(), wire::PING, &[]).await, Err(LinkError::BothOutboundOnly)));
    assert!(t.elapsed() < Duration::from_secs(2));
    assert_eq!(b.link.status().borrow().peers.get(&a.id()), Some(&orbiters_link::PeerPath::Unreachable));
}

/// VERIFY-F-L "Link": a request that is not idempotent is never sent twice by the link.
#[test]
fn only_reads_are_asked_again() {
    for k in orbiters_link::KINDS {
        // `vrchat.session.result` is told, not read: only its first copy counts there, and it changes what is said alone.
        let read = matches!(k.name, "vrchat.session.result" | "ping" | "hello" | "dial" | "pictures.index" | "pictures.prepare" | "history.changes" | "projects.read" | "projects.picture" | "avatar.read" | "friends.common");
        assert_eq!(k.idempotent, read, "{}", k.name);
    }
}

/// A reply whose guard turned off while it was being prepared is not written: only "not ready" goes (stream P, B10).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guarded_reply_is_not_written_once_its_guard_turns_off() {
    let board = MemoryBoard::new();
    let allowed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let g = allowed.clone();
    let handlers = Handlers::new()
        .on_request(wire::PICTURE_INDEX, |_, _| async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            Ok(bytes::Bytes::from_static(b"names of pictures"))
        })
        .guard(wire::PICTURE_INDEX, move || g.load(std::sync::atomic::Ordering::SeqCst));
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], handlers, Setup::default()).await;
    a.link.add_address(b.link.addr());
    let call = a.link.call(b.id(), wire::PICTURE_INDEX, &[1]);
    let flip = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        allowed.store(false, std::sync::atomic::Ordering::SeqCst);
    };
    let (reply, ()) = tokio::join!(call, flip);
    assert_eq!(reply.unwrap(), Reply::Failed("not ready".into()));
}

/// The direct path gone once the request was handled: the caller hears that its reply is missing, and never that nothing was
/// asked (a press done for another computer would be called "not sent").
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_with_no_way_back_is_no_request_that_never_came() {
    let board = MemoryBoard::new();
    let handled = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let h = handled.clone();
    let handlers = Handlers::new().on_request(wire::VRCHAT_THROUGH, move |_, _| {
        h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        async { Ok(bytes::Bytes::from_static(b"done")) }
    });
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], handlers, Setup::default()).await;
    a.link.add_address(b.link.addr());
    b.link.no_way_back_for_tests();
    let reply = a.link.call(b.id(), wire::VRCHAT_THROUGH, &[1]).await;
    assert!(matches!(reply, Ok(Reply::Failed(_))), "{reply:?}");
    assert_eq!(handled.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// What is pressed for another computer, handled there, with its answer still to come: `b` tells of each on the first channel and
/// answers once told to on the second.
fn held_actions() -> (Handlers, std::sync::Arc<std::sync::atomic::AtomicU64>, tokio::sync::mpsc::UnboundedReceiver<()>, std::sync::Arc<tokio::sync::Notify>) {
    let handled = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (arrived, arrives) = tokio::sync::mpsc::unbounded_channel();
    let answer = std::sync::Arc::new(tokio::sync::Notify::new());
    let (h, go) = (handled.clone(), answer.clone());
    let handlers = Handlers::new().on_request(wire::VRCHAT_THROUGH, move |_, _| {
        h.fetch_add(1, Ordering::SeqCst);
        let _ = arrived.send(());
        let go = go.clone();
        async move {
            go.notified().await;
            Ok(Bytes::from_static(b"done"))
        }
    });
    (handlers, handled, arrives, answer)
}

/// iroh closes the paths a connection can do without moments after it was made: here while an action is there and its answer is
/// still to come. It is done once, and its answer arrives. (iroh never closes the path it has selected, which on one computer is
/// the one used: what closes here is a path beside it.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_action_is_done_once_while_paths_close_before_its_answer() {
    const { assert!(!wire::VRCHAT_THROUGH.idempotent && wire::VRCHAT_THROUGH.direct_only) };
    let mut closed = false;
    // (When a spare path closes is iroh's to say: a few connections, until it is seen between the two. That the action is done once is asked
    // of each.)
    for _ in 0..8 {
        let board = MemoryBoard::new();
        let (handlers, handled, mut arrives, answer) = held_actions();
        let a = std::sync::Arc::new(device(1, &board, &[2], Handlers::new(), Setup::default()).await);
        let b = device(2, &board, &[1], handlers, Setup::default()).await;
        a.link.add_address(b.link.addr());
        let (from, to) = (a.clone(), b.id());
        let start = std::time::Instant::now();
        let call = tokio::spawn(async move { from.link.call(to, wire::VRCHAT_THROUGH, &[1]).await });
        tokio::time::timeout(Duration::from_secs(10), arrives.recv()).await.expect("it arrives");
        let mut seen = std::collections::HashSet::new();
        let looks = std::time::Instant::now();
        let mut over = false;
        while !over && looks.elapsed() < Duration::from_millis(1000) {
            if let Some((_, open)) = a.link.direct_paths_for_tests(b.id()) {
                over = seen.iter().any(|path| !open.contains(path));
                seen.extend(open);
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        answer.notify_one();
        let reply = call.await.unwrap();
        assert!(matches!(&reply, Ok(Reply::Ok(done)) if done.as_ref() == b"done"), "a path closed: {over}, {reply:?}");
        assert!(start.elapsed() < Duration::from_secs(15), "its answer was on a path that is over");
        assert_eq!(handled.load(Ordering::SeqCst), 1);
        closed |= over;
        std::sync::Arc::into_inner(a).unwrap().link.shutdown().await;
        b.link.shutdown().await;
        if closed {
            break;
        }
    }
    println!("a path closed between an action and its answer: {closed}");
}

/// The whole connection gone between an action and its answer: what the caller hears is that it cannot know, never that nothing
/// was sent, and the action is not sent again by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_action_whose_connection_ends_before_its_answer_is_not_said_to_be_unsent() {
    let board = MemoryBoard::new();
    let (handlers, handled, mut arrives, answer) = held_actions();
    let a = std::sync::Arc::new(device(1, &board, &[2], Handlers::new(), Setup::default()).await);
    let b = device(2, &board, &[1], handlers, Setup::default()).await;
    a.link.add_address(b.link.addr());
    let (from, to) = (a.clone(), b.id());
    let call = tokio::spawn(async move { from.link.call(to, wire::VRCHAT_THROUGH, &[1]).await });
    tokio::time::timeout(Duration::from_secs(10), arrives.recv()).await.expect("it arrives");
    b.link.disconnect(a.id());
    let reply = call.await.unwrap();
    assert!(matches!(reply, Err(LinkError::Closed(_) | LinkError::Timeout)), "{reply:?}");
    answer.notify_one();
    // The way is there again, and nothing of that action comes over it.
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(handled.load(Ordering::SeqCst), 1);
}

/// What gives way to everything else of the link has to see it: a file being sent, and large answers one after another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_else_is_sent_is_seen() {
    let board = MemoryBoard::new();
    let answers = |n: usize| move |_, _| async move { Ok(bytes::Bytes::from(vec![7u8; n])) };
    let handlers = Handlers::new().on_request(wire::PICTURE_INDEX, answers(100 << 10)).on_request(wire::AVATAR, answers(100 << 10));
    let a = device(1, &board, &[2], Handlers::new(), Setup::default()).await;
    let b = device(2, &board, &[1], handlers, Setup::default()).await;
    a.link.add_address(b.link.addr());
    a.link.call(b.id(), wire::AVATAR, &[1]).await.unwrap();
    assert!(!b.link.sends_besides(wire::AVATAR) && b.link.sends_besides(wire::PICTURE_INDEX));
    a.link.call(b.id(), wire::PICTURE_INDEX, &[1]).await.unwrap();
    assert!(b.link.sends_besides(wire::AVATAR));
    tokio::time::sleep(Duration::from_millis(2200)).await;
    assert!(!b.link.sends_besides(wire::AVATAR), "it is over");
}
