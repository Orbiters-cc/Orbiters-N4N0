//! What this process holds when it holds more than before, in its log (2026-12-26): "N4N0 takes 250 MB" is answered from
//! the person's own computer, where the pages, the account and the hours are theirs. Numbers only: the memory
//! ([`super::own`]), and the big blocks with the places of the program that asked for them (`diagnostics::big_blocks`).

use std::time::Duration;

/// The first look is once the app has settled; then one every [`EVERY`].
const SETTLED: Duration = Duration::from_secs(120);
const EVERY: Duration = Duration::from_secs(300);

/// Whether `now` MB is worth another line after `said`: a fifth more or less, and 15 MB at least.
fn moved(said: f32, now: f32) -> bool {
    (now - said).abs() >= (said * 0.2).max(15.0)
}

/// Watches this process, `role` in its lines, on a thread that sleeps five minutes at a time.
pub fn watch(role: &'static str) {
    // A bench in its sandbox asks sooner.
    let sooner = orbiters_core::paths::roots().and_then(|_| std::env::var("ORBITERS_MEMORY_EVERY").ok()?.parse().ok()).map(Duration::from_secs);
    let started = std::thread::Builder::new().name("memory-held".into()).stack_size(128 << 10).spawn(move || {
        crate::threads::lower_priority();
        let mut said = 0.0;
        std::thread::sleep(sooner.unwrap_or(SETTLED));
        loop {
            let own = super::own::now();
            if moved(said, own.private_working) {
                said = own.private_working;
                say(role, &own);
            }
            std::thread::sleep(sooner.unwrap_or(EVERY));
        }
    });
    if started.is_err() {
        orbiters_core::log_warn!("the memory is not watched: no thread");
    }
}

fn say(role: &'static str, own: &super::own::Own) {
    let [memory, commit, heap, heap_committed] = [own.private_working, own.commit, own.heap_used, own.heap_committed].map(|mb| mb.round() as u32);
    // i18n: not shown (the log)
    orbiters_core::log_info!(
        "memory of the {role}: {memory} MB, committed {commit} MB, its own data {heap} MB of {heap_committed} MB",
        role = orbiters_core::app_log::Word(role), memory = memory, commit = commit, heap = heap, heap_committed = heap_committed
    );
    #[cfg(windows)]
    {
        let mut held = orbiters_core::diagnostics::big_blocks::held();
        held.truncate(8);
        if !held.is_empty() {
            // i18n: not shown (the log)
            orbiters_core::log_info!("big blocks of the {role}: {held}", role = orbiters_core::app_log::Word(role), held = orbiters_core::diagnostics::big_blocks::Line(held));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_line_only_when_the_memory_moved() {
        assert!(super::moved(0.0, 60.0));
        assert!(!super::moved(60.0, 70.0));
        assert!(super::moved(60.0, 80.0));
        assert!(!super::moved(200.0, 230.0));
        assert!(super::moved(200.0, 100.0));
    }
}
