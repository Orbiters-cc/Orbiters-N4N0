//! What the built-in translator (M2M100 418M through ONNX Runtime) holds in memory, by ONNX Runtime's options (batch 12-02
//! footprint): `cargo run --example translate_memory -- [--no-prepack] [--opt 0|1|2|3] [--no-arena] [--exact-arena] [--shrink]
//! [--lines n] [--threads n] [--max-mb m]`. With `--max-mb`, it fails when this process's private bytes once the translator
//! rested after batches of eight lines are over `m` (the gate: `--max-mb 1300`; 2028 MB before batch 1202's fix).
//! Prints this process's private bytes and working set after loading, after translating, and after letting it go. Reads the
//! models where the app keeps them (read only); needs `ORBITERS_ONNXRUNTIME` pointing at the app's `onnxruntime.dll`.

use std::sync::atomic::Ordering;

#[cfg(windows)]
fn memory() -> (f64, f64) {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        ws: usize,
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: the current process's pseudo handle and a structure of the size said.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.private as f64 / 1048576.0, c.ws as f64 / 1048576.0)
}

#[cfg(not(windows))]
fn memory() -> (f64, f64) {
    (0.0, 0.0)
}

fn say(what: &str) {
    let (private, ws) = memory();
    println!("{what:24} private {private:8.1} MB  working set {ws:8.1} MB");
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok());
    if args.iter().any(|a| a == "--no-prepack") {
        orbiters_translate::ocr::PREPACKING.store(false, Ordering::Relaxed);
    }
    if args.iter().any(|a| a == "--no-arena") {
        orbiters_translate::ocr::CPU_ARENA.store(false, Ordering::Relaxed);
    }
    if args.iter().any(|a| a == "--exact-arena") {
        orbiters_translate::ocr::EXACT_ARENA.store(true, Ordering::Relaxed);
    }
    if args.iter().any(|a| a == "--shrink") {
        orbiters_translate::ocr::SHRINK.store(true, Ordering::Relaxed);
    }
    if let Some(level) = value("--opt") {
        orbiters_translate::ocr::OPTIMIZATION.store(level as u8, Ordering::Relaxed);
    }
    let lines = value("--lines").unwrap_or(40);
    let threads = value("--threads").unwrap_or(2);
    say("start");
    orbiters_translate::ocr::start_runtime()?;
    say("runtime");
    let began = std::time::Instant::now();
    let mut t = orbiters_translate::builtin::Builtin::load(threads)?;
    println!("loaded in {} ms", began.elapsed().as_millis());
    say("loaded");
    let samples = [("関係者以外立入禁止", "ja"), ("ようこそ！ゆっくりしていってね", "ja"), ("Bienvenue dans notre monde", "fr"), ("Willkommen in der Bar", "de"), ("이 문을 열지 마세요", "ko"), ("Добро пожаловать", "ru"), ("出口はこちら", "ja"), ("Bitte nicht berühren", "de")];
    let began = std::time::Instant::now();
    for i in 0..lines {
        let (line, source) = samples[i % samples.len()];
        let _ = t.line(line, source, "en")?;
        if i == 0 {
            say("after 1 line");
        }
    }
    println!("{lines} lines in {} ms ({:.0} ms a line)", began.elapsed().as_millis(), began.elapsed().as_millis() as f64 / lines as f64);
    say("after lines");
    let items: Vec<(&str, &str)> = samples.to_vec();
    for _ in 0..5 {
        t.lines(&items, "en", &mut |_, _| {})?;
    }
    say("after batches of 8");
    let began = std::time::Instant::now();
    t.rest();
    println!("rested in {} ms", began.elapsed().as_millis());
    say("rested");
    let (after, _) = memory();
    drop(t);
    say("dropped");
    if let Some(most) = value("--max-mb") {
        anyhow::ensure!(after <= most as f64, "over the ceiling: {after:.0} MB > {most} MB");
    }
    Ok(())
}
