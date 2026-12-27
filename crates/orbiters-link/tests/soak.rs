//! Many small requests at once on one connection, and a device removed while it is sending requests. (A blob whose connection
//! drops part way: `two_devices.rs`.)

mod common;

use bytes::Bytes;
use common::*;
use orbiters_link::memory::MemoryBoard;
use orbiters_link::wire;
use orbiters_link::{Handlers, Reply};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn echo() -> Handlers {
    Handlers::new().on_request(wire::PICTURE_INDEX, |_from, body: Bytes| async move { Ok(body) })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn soak() {
    let board = MemoryBoard::new();
    let a = device(1, &board, &[2], echo(), Setup::default()).await;
    let b = device(2, &board, &[1], echo(), Setup::default()).await;
    published(&board, b.id()).await;

    // 32 at a time (the connection's stream limit).
    let a_link = Arc::new(a);
    let n = 500usize;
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
    let served = || b.link.counters().requests_served.load(Ordering::Relaxed);
    let before = served();
    tokio::time::timeout(Duration::from_secs(20), async {
        while served() < before + 50 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("requests flow");
    b.peers.remove(&a_link.id());
    b.link.peers_changed();
    // Counted from the removal on: a pause of this thread before it is no request served after it.
    let served_at_removal = served();
    tokio::time::sleep(Duration::from_millis(300)).await;
    stop.store(true, Ordering::Relaxed);
    let (ok, refused) = flowing.await.unwrap();
    let served_after = served() - served_at_removal;
    assert!(ok > 0 && refused > 0);
    assert!(served_after <= 32, "at most what was already in flight: {served_after}");
}
