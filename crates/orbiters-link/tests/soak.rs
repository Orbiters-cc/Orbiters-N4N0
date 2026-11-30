//! The soak (SPEC.md, stream L): many small requests at once, a 200 MB blob whose connection is dropped part way and
//! resumed, and a device removed while it is sending requests. Prints its timings (`-- --nocapture`); the numbers in
//! LINK.md come from a release build of this test (`cargo test --release -p orbiters-link --test soak -- --nocapture`).

mod common;

use bytes::Bytes;
use common::*;
use orbiters_link::memory::MemoryBoard;
use orbiters_link::wire;
use orbiters_link::{BlobError, FetchReason, Handlers, Reply};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn echo() -> Handlers {
    Handlers::new().on_request(wire::PICTURE_INDEX, |_from, body: Bytes| async move { Ok(body) })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn soak() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], echo(), Setup::default()).await;
    let b = device(2, &board, &[1], echo(), Setup::default()).await;
    published(&board, b.id()).await;

    // Time to the first answer on a new connection (the mailbox read, the dial, the handshake, one request).
    let t = Instant::now();
    assert_eq!(a.link.call(b.id(), wire::PING, &[]).await.unwrap(), Reply::Ok(Bytes::new()));
    println!("first answer on a new connection (loopback): {:?}", t.elapsed());
    let t = Instant::now();
    a.link.call(b.id(), wire::PING, &[]).await.unwrap();
    println!("one request on the open connection: {:?}", t.elapsed());

    // Many small requests, 32 at a time (the connection's stream limit).
    let a_link = Arc::new(a);
    let n = 5_000usize;
    let t = Instant::now();
    let mut pending = tokio::task::JoinSet::new();
    let mut done = 0usize;
    for i in 0..n {
        let a = a_link.clone();
        let to = b.id();
        pending.spawn(async move {
            let body = format!("request {i}");
            let reply = a.link.call(to, wire::PICTURE_INDEX, body.as_bytes()).await.unwrap();
            assert_eq!(reply, Reply::Ok(Bytes::from(body)));
        });
        if pending.len() >= 32 {
            pending.join_next().await.unwrap().unwrap();
            done += 1;
        }
    }
    while let Some(r) = pending.join_next().await {
        r.unwrap();
        done += 1;
    }
    assert_eq!(done, n);
    println!("{n} small requests: {:?} ({:.0} a second)", t.elapsed(), n as f64 / t.elapsed().as_secs_f64());

    // A 200 MB blob, its connection dropped at about 60 MB, then resumed.
    let size: u64 = 200 << 20;
    let (file, hash) = random_file(b.dir.path(), "big.ply", size, 11);
    b.source.add(file.clone()).unwrap();
    let a = a_link.clone();
    let counters = a.link.counters();
    let t = Instant::now();
    let first = {
        let fetch = a.link.fetch_blob(b.id(), hash, FetchReason::Asked);
        let cut = async {
            while counters.blob_bytes_received.load(Ordering::Relaxed) < (60 << 20) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            a.link.disconnect(b.id());
        };
        tokio::join!(fetch, cut).0
    };
    assert!(matches!(first, Err(BlobError::Interrupted)), "{first:?}");
    let got = a.link.fetch_blob(b.id(), hash, FetchReason::Asked).await.unwrap();
    let took = t.elapsed();
    let received = counters.blob_bytes_received.load(Ordering::Relaxed);
    println!("200 MB with a drop at 60 MB, resumed and verified: {took:?} ({:.0} MB/s); received {} MB in all", 200.0 / took.as_secs_f64(), received >> 20);
    assert!(received <= size + (1 << 20), "only the missing part was sent again: {received}");
    assert_eq!(std::fs::metadata(&got).unwrap().len(), size);
    let mut h = blake3::Hasher::new();
    h.update_reader(std::fs::File::open(&got).unwrap()).unwrap();
    assert_eq!(*h.finalize().as_bytes(), hash);
    std::fs::remove_file(&got).unwrap();
    std::fs::remove_file(&file).unwrap();

    // Removed while requests are flowing: everything after the removal is refused, and the connection is closed.
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flowing = {
        let a = a_link.clone();
        let to = b.id();
        let stop = stop.clone();
        tokio::spawn(async move {
            let (mut ok, mut refused) = (0u32, 0u32);
            while !stop.load(Ordering::Relaxed) {
                match a.link.call(to, wire::PING, &[]).await {
                    Ok(Reply::Ok(_)) => ok += 1,
                    _ => refused += 1,
                }
            }
            (ok, refused)
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    let served_at_removal = b.link.counters().requests_served.load(Ordering::Relaxed);
    b.peers.remove(&a_link.id());
    b.link.peers_changed();
    tokio::time::sleep(Duration::from_millis(500)).await;
    stop.store(true, Ordering::Relaxed);
    let (ok, refused) = flowing.await.unwrap();
    let served_after = b.link.counters().requests_served.load(Ordering::Relaxed) - served_at_removal;
    println!("removed mid-connection: {ok} answered before, {refused} refused after, {served_after} served after the removal");
    assert!(ok > 0 && refused > 0);
    assert!(served_after <= 32, "at most what was already in flight: {served_after}");
}
