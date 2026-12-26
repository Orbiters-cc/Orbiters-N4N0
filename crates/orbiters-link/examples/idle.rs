//! An idle link, as the tray service runs it, for measuring its cost from outside (LINK.md, "Cost"):
//! `cargo run --release -p orbiters-link --example idle -- [--seconds 120] [--network] [--peer]`.
//!
//! Without `--network` it listens on loopback only (no firewall prompt). `--peer` starts a second device in the same
//! process, approved by the first, and keeps one connection open between them (the cost of a linked, idle pair).
//! Prints its process id, so a sampler can read its CPU time and private bytes. For sizes, build it from a workspace of its
//! own that depends on this crate (here the crate's dev-dependencies turn on iroh's `metrics` and `test-utils`).

use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs};
use orbiters_link::{device_id_of, Bind, Config, Handlers, Link, Reply};
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seconds: u64 = args.iter().position(|a| a == "--seconds").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(120);
    let network = args.iter().any(|a| a == "--network");
    let peer = args.iter().any(|a| a == "--peer");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).max_blocking_threads(2).enable_all().build().unwrap();
    runtime.block_on(async {
        let dir = std::env::temp_dir().join(format!("orbiters-link-idle-{}", std::process::id()));
        let board = MemoryBoard::new();
        let (ka, kb) = ([11u8; 32], [12u8; 32]);
        let make = |key: [u8; 32], other: [u8; 32], sub: &str| {
            let mut c = Config::new(key, dir.join(sub));
            c.bind = if network { Bind::Network } else { Bind::Loopback }; // network: asked for (--network)
            c.lan_discovery = false;
            c.port_mapping = false;
            Link::start(c, MemoryPeers::new([device_id_of(&other)]), board.device(device_id_of(&key)), Arc::new(NoBlobs), Arc::new(FixedCost::default()), Handlers::new())
        };
        let a = make(ka, kb, "a").await.unwrap();
        let b = if peer { Some(make(kb, ka, "b").await.unwrap()) } else { None };
        if let Some(b) = &b {
            a.add_address(b.addr());
            let t = std::time::Instant::now();
            assert!(matches!(a.call(b.id(), orbiters_link::wire::PING, &[]).await, Ok(Reply::Ok(_))));
            println!("first answer: {:?}", t.elapsed());
        }
        println!("pid {} idle for {seconds} s", std::process::id());
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        if let Some(b) = b {
            b.shutdown().await;
        }
        a.shutdown().await;
        let _ = std::fs::remove_dir_all(&dir);
    });
}
