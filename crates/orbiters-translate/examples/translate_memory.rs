//! What the built-in translator (M2M100 418M through ONNX Runtime) holds in memory, by ONNX Runtime's options (batch 12-02
//! footprint): `cargo run --example translate_memory -- [--no-prepack] [--opt 0|1|2|3] [--no-arena] [--exact-arena] [--shrink]
//! [--lines n] [--threads n] [--max-mb m]`. With `--max-mb`, it fails when this process's private bytes once the translator
//! rested after batches of eight lines are over `m` (the gate: `--max-mb 1300`; 2028 MB before batch 1202's fix).
//! Prints this process's private bytes and working set after loading, after translating, and after letting it go. Reads the
//! models where the app keeps them (read only); needs `ORBITERS_ONNXRUNTIME` pointing at the app's `onnxruntime.dll`.
//!
//! `--download` first downloads what is missing, as the app does. On a Mac the same numbers are macOS's own count of the process's memory;
//! run it with `MallocLargeCache=0`, as the app starts the overlay there: without it macOS's allocator keeps some 340 MB of a translator let go.
//!
//! Batch 1230 (stream "memory"): `--parts n` takes the output projection in n slices; `--whole` loads the decoder as downloaded instead of in parts (`orbiters_translate::lm_parts`);
//! `--reload` times what the first line after the translator was let go costs (load and line); `--max-peak-mb m` fails when the most it held while translating is over m (the gate: `--max-peak-mb 900`); `--compare` translates a corpus with
//! both decoders, one line at a time and in batches of eight, and fails on any word that differs.

use std::sync::atomic::Ordering;

#[cfg(windows)]
fn memory() -> (f64, f64) {
    let (private, ws, _) = memory_and_peak();
    (private, ws)
}

/// Private bytes and working set now, and the most private bytes this process ever held (its peak commit), in MB.
#[cfg(windows)]
fn memory_and_peak() -> (f64, f64, f64) {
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
    (c.private as f64 / 1048576.0, c.ws as f64 / 1048576.0, c.peak_pagefile as f64 / 1048576.0)
}

#[cfg(not(windows))]
fn memory() -> (f64, f64) {
    let (private, ws, _) = memory_and_peak();
    (private, ws)
}

/// The memory macOS counts for this process (Activity Monitor's "Memory"), what of it is in RAM, and the most it ever was, in MB.
#[cfg(target_os = "macos")]
fn memory_and_peak() -> (f64, f64, f64) {
    extern "C" {
        fn proc_pid_rusage(pid: i32, flavour: i32, into: *mut u64) -> i32;
    }
    // `rusage_info_v4` of <sys/resource.h>: a UUID, then 64-bit counts.
    let mut said = [0u64; 64];
    // SAFETY: this process's own counts, into more room than the structure takes.
    unsafe { proc_pid_rusage(std::process::id() as i32, 4, said.as_mut_ptr()) };
    let mb = |i: usize| said[i] as f64 / 1048576.0;
    (mb(9), mb(8), mb(30))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn memory_and_peak() -> (f64, f64, f64) {
    (0.0, 0.0, 0.0)
}

fn say(what: &str) {
    let (private, ws, peak) = memory_and_peak();
    println!("{what:24} private {private:8.1} MB  working set {ws:8.1} MB  peak private {peak:8.1} MB");
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok());
    if args.iter().any(|a| a == "--whole") {
        orbiters_translate::lm_parts::ON.store(false, Ordering::Relaxed);
    }
    if let Some(n) = value("--parts") {
        orbiters_translate::lm_parts::PARTS_NOW.store(n, Ordering::Relaxed);
    }
    if args.iter().any(|a| a == "--compare") {
        return compare(value("--threads").unwrap_or(2));
    }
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
    // `--download`: what is missing of every model first, as the app does (into `ORBITERS_TRANSLATE_MODELS`).
    if args.iter().any(|a| a == "--download") {
        let (began, mut last) = (std::time::Instant::now(), 0);
        let files: Vec<_> = orbiters_translate::models::all().into_iter().chain(orbiters_translate::builtin::FILES).collect();
        orbiters_translate::models::install_files(&files, &std::sync::atomic::AtomicBool::new(false), &mut |done, total| {
            if done * 20 / total.max(1) > last {
                last = done * 20 / total.max(1);
                println!("{} % after {:.0} s", last * 5, began.elapsed().as_secs_f32());
            }
        })?;
    }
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
    // What a short label's ways of being written cost (batch 1233): eight weighed in one step.
    let written: Vec<(&str, &str, &str)> = [("open the cabin", "ouvrir la cabane"), ("red lantern", "lanterne rouge"), ("sauna volume", "volume du sauna"), ("leave castle", "quitter le château"), ("hide lanterns", "masquer les lanternes"), ("next song", "chanson suivante"), ("start button", "bouton de démarrage"), ("fog off", "brouillard désactivé")].map(|(l, w)| (l, "en", w)).to_vec();
    let weighing = std::time::Instant::now();
    for _ in 0..5 {
        t.weigh(&written, "fr")?;
    }
    println!("eight weighed in {} ms", weighing.elapsed().as_millis() / 5);
    say("after weighing");
    let began = std::time::Instant::now();
    t.rest();
    println!("rested in {} ms", began.elapsed().as_millis());
    say("rested");
    let (after, _) = memory();
    if args.iter().any(|a| a == "--print") {
        for (line, source) in &items {
            println!("{source} {line} -> {}", t.line(line, source, "en")?);
        }
    }
    drop(t);
    say("dropped");
    // `--wait s`: stays so for that long, for the system's own tools to look at (`vmmap --summary`).
    if let Some(s) = value("--wait") {
        std::thread::sleep(std::time::Duration::from_secs(s as u64));
        say("a while later");
    }
    // `--reload`: what the first translation after the translator was let go costs (the model files are in the system's file cache by now,
    // as they are after a rest in the app): the load and the first line, timed together.
    if args.iter().any(|a| a == "--reload") {
        let began = std::time::Instant::now();
        let mut t = orbiters_translate::builtin::Builtin::load(threads)?;
        let loaded = began.elapsed().as_millis();
        let _ = t.line(samples[0].0, samples[0].1, "en")?;
        println!("reload {loaded} ms, then the first line: {} ms in all", began.elapsed().as_millis());
        say("reloaded, one line");
    }
    if let Some(most) = value("--max-mb") {
        anyhow::ensure!(after <= most as f64, "over the ceiling: {after:.0} MB > {most} MB");
    }
    // `--max-peak-mb`: the most it held while translating (batch 1230: 2028 MB with the decoder as downloaded, `--whole`; about 600 in parts).
    if let Some(most) = value("--max-peak-mb") {
        let (_, _, peak) = memory_and_peak();
        anyhow::ensure!(peak <= most as f64, "translating held more than the ceiling: {peak:.0} MB > {most} MB");
    }
    Ok(())
}

/// Lines of signs and notices in the model's languages, as worlds show them.
const CORPUS: &[(&str, &str)] = &[
    ("関係者以外立入禁止", "ja"), ("ようこそ！ゆっくりしていってね", "ja"), ("出口はこちら", "ja"), ("撮影禁止", "ja"), ("本日のおすすめメニュー", "ja"),
    ("足元にご注意ください", "ja"), ("この先は危険です", "ja"), ("お手洗いは二階です", "ja"), ("営業時間 午前十時から午後八時まで", "ja"),
    ("Bienvenue dans notre monde", "fr"), ("Sortie de secours", "fr"), ("Ne pas toucher, s'il vous plaît", "fr"), ("La boutique ouvre à neuf heures", "fr"),
    ("Willkommen in der Bar", "de"), ("Bitte nicht berühren", "de"), ("Notausgang", "de"), ("Rauchen verboten", "de"), ("Heute geschlossen", "de"),
    ("이 문을 열지 마세요", "ko"), ("환영합니다", "ko"), ("비상구", "ko"), ("사진 촬영 금지", "ko"), ("오늘의 메뉴", "ko"),
    ("Добро пожаловать", "ru"), ("Выход", "ru"), ("Не трогать", "ru"), ("Осторожно, окрашено", "ru"), ("Магазин закрыт на обед", "ru"),
    ("Bienvenidos a la fiesta", "es"), ("Prohibido fumar", "es"), ("Salida de emergencia", "es"), ("No tocar las obras", "es"),
    ("Benvenuti nel nostro mondo", "it"), ("Uscita di sicurezza", "it"), ("Vietato fumare", "it"),
    ("Bem-vindo ao clube", "pt"), ("Saída de emergência", "pt"), ("Proibido tocar", "pt"),
    ("欢迎光临", "zh"), ("请勿吸烟", "zh"), ("安全出口", "zh"), ("小心地滑", "zh"),
    ("Witamy w naszym świecie", "pl"), ("Wyjście ewakuacyjne", "pl"), ("Welkom in de bar", "nl"), ("Nooduitgang", "nl"),
    ("Hoş geldiniz", "tr"), ("Acil çıkış", "tr"), ("Ласкаво просимо", "uk"), ("Вихід", "uk"),
    ("مرحبا بكم", "ar"), ("مخرج الطوارئ", "ar"), ("ยินดีต้อนรับ", "th"), ("Chào mừng bạn", "vi"),
    ("Please do not feed the animals", "en"), ("Welcome to the night club", "en"),
];

/// [`CORPUS`] into English and French with both decoders, a line at a time and in batches of eight: the same words, or the run fails.
fn compare(threads: usize) -> anyhow::Result<()> {
    let run = |parts: bool| -> anyhow::Result<Vec<String>> {
        orbiters_translate::lm_parts::ON.store(parts, Ordering::Relaxed);
        let mut t = orbiters_translate::builtin::Builtin::load(threads)?;
        let mut out = Vec::new();
        for target in ["en", "fr"] {
            for (line, source) in CORPUS {
                out.push(t.line(line, source, target)?);
            }
            for chunk in CORPUS.chunks(8) {
                let mut got = vec![String::new(); chunk.len()];
                t.lines(chunk, target, &mut |i, s| got[i] = s)?;
                out.extend(got);
            }
        }
        say(if parts { "parts" } else { "whole" });
        Ok(out)
    };
    let whole = run(false)?;
    let parts = run(true)?;
    let differ: Vec<_> = whole.iter().zip(&parts).filter(|(a, b)| a != b).collect();
    for (a, b) in &differ {
        println!("differs: {a:?} / {b:?}");
    }
    println!("{} translations compared, {} differ", whole.len(), differ.len());
    anyhow::ensure!(differ.is_empty(), "the decoder in parts translates differently");
    Ok(())
}
