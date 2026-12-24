//! Two disposable direct endpoints. No desktop, account, profile or server.
//! See docs/devices-sync.md for the two-machine and real worker invocations.
use orbiters_core::locks::*;
use orbiters_device_reconstruct::*;
use orbiters_link::{device_id_of, memory::MemoryBoard, new_secret_key};
use std::sync::atomic::Ordering;
use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
mod support;
use support::*;

fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Acquire)
}
fn stop(ex: &Exchange) {
    if let Some(view) = ex.snapshot() {
        for job in view.jobs {
            ex.command(Command::Stop(job.dir))
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(6)
            && ex.snapshot().unwrap().jobs.iter().any(|j| !matches!(j.state, State::Stopped | State::Finished | State::Failed(_) | State::Local(_)))
        {
            thread::sleep(Duration::from_millis(50));
        }
    }
    ex.stop();
}
fn times(begin: Instant, worker: Instant, training: Instant, back: Instant) {
    let now = Instant::now();
    let seconds = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64();
    println!(
        "Transfer {:.3} s | start {:.3} s | training {:.3} s | back {:.3} s | total {:.3} s",
        seconds(begin, worker),
        seconds(worker, training),
        seconds(training, back),
        seconds(back, now),
        seconds(begin, now)
    );
}
fn main() {
    thread::spawn(|| {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async { tokio::signal::ctrl_c().await.unwrap() });
        INTERRUPTED.store(true, Ordering::Release);
        eprintln!("Stopping the job and closing the link.");
    });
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
            println!("Waiting up to one hour for remote_3d send on the same LAN. Paste the code there. Press Ctrl-C to stop.");
            let mut active = None;
            let mut last = None;
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(3600) && !interrupted() {
                let jobs = b.snapshot().unwrap().jobs;
                if let Some(j) = jobs.first() {
                    if let State::Failed(reason) = j.state {
                        eprintln!("Helping computer could not finish the job ({reason:?}).");
                        break;
                    }
                    active.get_or_insert_with(Instant::now);
                    let status = (j.state, j.sent, j.progress, j.first);
                    if last != Some(status) {
                        println!("{:?} | {} input bytes | {:.1}% | early view {}", j.state, j.sent, j.progress as f32 / 10., j.first);
                        last = Some(status)
                    }
                } else if let Some(begin) = active {
                    if let (Some(worker), Some(back)) = (q.start_time(), *q.finished.locked()) {
                        times(begin.min(worker), worker, q.training.locked().unwrap_or(worker), back);
                    } else {
                        eprintln!("Job ended before the worker finished.")
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
            if interrupted() || start.elapsed() >= Duration::from_secs(3600) {
                stop(&b);
                q.cancel(&root);
                return;
            }
            b.stop();
            return;
        }
        "send" => {
            let capture = PathBuf::from(args.next().expect("send <capture copy>"));
            println!("Paste the one-use code printed by serve, then press Enter.");
            let (tx, rx) = std::sync::mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(std::io::stdin().lines().next());
            });
            let shared = loop {
                if interrupted() {
                    return;
                }
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Some(Ok(code))) => break orbiters_pictures::from_hex(code.trim()).expect("one-use code"),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    _ => return,
                }
            };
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
    println!("Waiting for a direct connection.");
    connect(&bg, other);
    if interrupted() {
        a.stop();
        b.stop();
        return;
    }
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
    let (mut worker, mut training, mut back) = (None, None, None);
    loop {
        if interrupted() {
            stop(&a);
            stop(&b);
            return;
        }
        let snap = a.snapshot().unwrap();
        assert!(snap.error.is_none() && snap.refusals.is_empty(), "{:?} {:?}", snap.error, snap.refusals);
        if let Some(job) = snap.jobs.first() {
            if last.as_ref() != Some(job) {
                println!(
                    "{:.3}s {:?} | {} sent | {} received | {:.1}% | early view {}",
                    start.elapsed().as_secs_f64(),
                    job.state,
                    job.sent,
                    job.received,
                    job.progress as f32 / 10.,
                    job.first
                );
                last = Some(job.clone())
            }
            match job.state {
                State::Queued | State::Running => {
                    worker.get_or_insert_with(Instant::now);
                    if job.progress > 0 {
                        training.get_or_insert_with(Instant::now);
                    }
                }
                State::Returning => {
                    back.get_or_insert_with(Instant::now);
                }
                State::Finished => {
                    let end = back.unwrap_or_else(Instant::now);
                    let run = worker.unwrap_or(end);
                    println!("Sender timings sampled from progress reports");
                    times(start, run, training.unwrap_or(run), end);
                    break;
                }
                State::Failed(_) | State::Local(_) | State::Stopped => panic!("handoff failed: {job:?}"),
                _ => (),
            }
        }
        assert!(start.elapsed() < Duration::from_secs(3600));
        thread::sleep(Duration::from_millis(25));
    }
    a.stop();
    b.stop();
    drop(keep);
}
