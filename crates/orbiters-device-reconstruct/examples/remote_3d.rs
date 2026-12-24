//! Two disposable direct endpoints. No desktop, account, profile or server.
//! See docs/devices-sync.md for the two-machine and real worker invocations.
use orbiters_device_reconstruct::*;
use orbiters_link::{device_id_of, memory::MemoryBoard, new_secret_key};
use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
mod support;
use support::*;

fn main() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "loopback".into());
    let board = MemoryBoard::new();
    let a = Exchange::default();
    let b = Exchange::default();
    let mut keep = None;
    let (secret, other, lan, capture) = match mode.as_str() {
        "serve" => {
            let shared = new_secret_key();
            let sender = blake3::derive_key("3d demo sender", &shared);
            let worker = blake3::derive_key("3d demo worker", &shared);
            let q = Sandbox::new(root.join("worker"), args.next().map(PathBuf::from));
            let bg = link(&board, &root, worker, device_id_of(&sender), Some(&b), Some(shared));
            attach(&b, &bg, device_id_of(&sender), &q, "demo");
            println!("One-use code for send (keep private): {}", orbiters_pictures::hex(&shared));
            let mut active = false;
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(3600) {
                let jobs = b.snapshot().unwrap().jobs;
                if !jobs.is_empty() {
                    active = true;
                    println!("{jobs:?}")
                } else if active {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
            b.stop();
            return;
        }
        "send" => {
            let capture = PathBuf::from(args.next().expect("send <capture copy>"));
            let shared = orbiters_pictures::from_hex(std::io::stdin().lines().next().expect("paste the one-use code").unwrap().trim()).expect("one-use code");
            (blake3::derive_key("3d demo sender", &shared), device_id_of(&blake3::derive_key("3d demo worker", &shared)), Some(shared), capture)
        }
        "loopback" => {
            let sender = new_secret_key();
            let worker = new_secret_key();
            let capture = args.next().map(PathBuf::from).unwrap_or_else(|| {
                let dir = root.join("sample");
                fixture(&dir, 16 << 20);
                dir
            });
            let q = Sandbox::new(root.join("worker"), args.next().map(PathBuf::from));
            let bg = link(&board, &root.join("other"), worker, device_id_of(&sender), Some(&b), None);
            attach(&b, &bg, device_id_of(&sender), &q, "demo");
            keep = Some(bg);
            (sender, device_id_of(&worker), None, capture)
        }
        _ => panic!("serve [worker] | send <capture copy> | loopback [capture copy] [worker]"),
    };
    let capture = capture.canonicalize().expect("capture copy");
    assert!(capture.join("manifest.json").is_file() && !capture.join("reconstruction").exists(), "use an unreconstructed copy");
    let queue = Sandbox::new(root.join("sender"), None);
    let bg = link(&board, &root, secret, other, Some(&a), lan);
    attach(&a, &bg, other, &queue, "demo");
    connect(&bg, other);
    let start = Instant::now();
    a.command(Command::Make {
        dir: capture,
        target: Target::Device({
            use base64::Engine;
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(other.as_bytes())
        }),
        wait: false,
    });
    let mut last = None;
    loop {
        let snap = a.snapshot().unwrap();
        assert!(snap.error.is_none(), "{:?}", snap.error);
        if let Some(job) = snap.jobs.first() {
            if last.as_ref() != Some(job) {
                println!("{:.3}s {job:?}", start.elapsed().as_secs_f64());
                last = Some(job.clone())
            }
            match job.state {
                State::Finished => break,
                State::Failed(_) | State::Local(_) | State::Stopped => panic!("handoff failed: {job:?}"),
                _ => (),
            }
        }
        assert!(start.elapsed() < Duration::from_secs(3600));
        thread::sleep(Duration::from_millis(50));
    }
    a.stop();
    b.stop();
    drop(keep);
}
