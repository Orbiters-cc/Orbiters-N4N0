//! What the owner's screen's pacing saw, to the microsecond, for a live test: `ORBITERS_SCREEN_TRACE=<file>` (a developer's; nothing is
//! written without it). A line each: microseconds, `f` and the number of a frame VRChat drew, `c` a finger's contact value as VRChat sent it
//! (its avatar measures those once a frame: they check `f`), `e` an echoed pointer, `s` the pointer a step sent.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

struct Trace {
    start: Instant,
    out: Mutex<(BufWriter<File>, u32)>,
}

static TRACE: LazyLock<Option<Trace>> = LazyLock::new(|| {
    let file = File::create(std::env::var_os("ORBITERS_SCREEN_TRACE")?).ok()?;
    Some(Trace { start: Instant::now(), out: Mutex::new((BufWriter::new(file), 0)) })
});

pub(crate) fn line(kind: char, value: i64) {
    let Some(trace) = TRACE.as_ref() else { return };
    let Ok(mut out) = trace.out.lock() else { return };
    let _ = writeln!(out.0, "{} {kind} {value}", trace.start.elapsed().as_micros());
    out.1 += 1;
    if out.1 % 64 == 0 {
        let _ = out.0.flush();
    }
}
