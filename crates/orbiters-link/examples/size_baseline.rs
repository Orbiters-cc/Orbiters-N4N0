//! The same runtime, the HTTPS stack the desktop already ships (reqwest, hyper, rustls with ring) and the same non-iroh
//! crates as `idle`, without the link: the difference between the two release binaries estimates what iroh and this
//! crate add to `orbiters-desktop.exe` (LINK.md, "Cost"). `--get <url>` keeps the HTTPS code alive; nothing is fetched
//! without it.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    runtime.block_on(async {
        let record = orbiters_link::wire::LinkRecord { v: 1, ..Default::default() };
        let bytes = record.to_bytes();
        let hash = blake3::hash(&bytes);
        let daemon = args.iter().any(|a| a == "--mdns").then(|| mdns_sd::ServiceDaemon::new().ok()); // network: asked for (--mdns)
        if let Some(url) = args.iter().position(|a| a == "--get").and_then(|i| args.get(i + 1)) {
            let client = reqwest::Client::builder().build().unwrap();
            let body = client.get(url).send().await.unwrap().bytes().await.unwrap();
            println!("{}", body.len());
        }
        println!("{} {} {}", bytes.len(), hash, daemon.is_some());
    });
}
