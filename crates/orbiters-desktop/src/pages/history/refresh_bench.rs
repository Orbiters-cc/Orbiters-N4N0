//! 10WH: what the History page does in ten minutes of friends coming and going, on a made-up history. The same file measures the program of
//! before (it uses nothing the change brought). The history is made by `cargo run -p orbiters-core --example history_refresh -- make <file> <size>`:
//!
//! `HISTORY_DB=<file> cargo test -p orbiters-desktop --bin orbiters-desktop history::refresh_bench -- --ignored --nocapture`

use super::*;
use std::time::Instant;

/// The page's look at its files, and the reading it asks for, taken. `look`: another number each time (another visit of the page looks at once,
/// the page left open does within [`LOOK_EVERY`]). Gives how long the window's own thread was held by it.
pub(super) fn reading(state: &mut State, ctx: &egui::Context, look: u64, account: &str) -> Duration {
    let start = Instant::now();
    let (mut asked, mut held) = (false, Duration::ZERO);
    loop {
        let t = Instant::now();
        state.refresh(ctx, look, Some(account));
        held += t.elapsed();
        asked |= state.loading.running();
        if asked && !state.loading.running() {
            return held;
        }
        assert!(start.elapsed() < Duration::from_secs(600), "no reading");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore]
fn ten_minutes_of_friends_coming_and_going() {
    let account = "usr_00000000-0000-4000-8000-0000000010f6";
    let made = std::env::var("HISTORY_DB").expect("HISTORY_DB: a history made by the example history_refresh");
    let path = orbiters_core::history_store::file(account);
    assert!(path.starts_with(orbiters_core::paths::test_roots().config.clone()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(&made, &path).unwrap();
    let friends = |sql: &str| orbiters_core::history_store::open(&path).unwrap().execute_batch(sql).unwrap();
    friends("INSERT OR IGNORE INTO users (id, vrc_id) VALUES (1, 'usr_friend'); INSERT OR REPLACE INTO sessions VALUES (1, 0, 100, 130);");
    let ctx = egui::Context::default();
    let mut state = State::default();
    let now = visited::now();
    // One refresh: the file changed, the page looks, reads and is laid out. (all of it, the window's thread) in ms.
    let mut one = |state: &mut State, look: u64| {
        let t = Instant::now();
        let mut held = reading(state, &ctx, look, account);
        let l = Instant::now();
        let shown = state.timeline(false, now).unwrap();
        held += l.elapsed();
        (t.elapsed().as_secs_f64() * 1e3, held.as_secs_f64() * 1e3, shown.visits.len())
    };
    let first = one(&mut state, 0);
    println!("{} visits shown; first opening {:.1} ms, of the window's thread {:.1} ms", first.2, first.0, first.1);
    let (readings, layouts) = (state.visits_serial, state.serial);
    // The recorder writes who is online at least every 30 s: 20 times in ten minutes.
    let mut all: Vec<(f64, f64)> = Vec::new();
    for n in 1..=20 {
        friends(&format!("UPDATE sessions SET end_at = {}", 130 + n * 30));
        let (whole, held, _) = one(&mut state, n);
        all.push((whole, held));
    }
    let say = |what: &str, mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        println!("{what}: median {:.2} ms, worst {:.2} ms, ten minutes {:.0} ms", (v[9] + v[10]) / 2.0, v[19], v.iter().sum::<f64>());
    };
    println!("20 writes of friends: {} times new history taken in, {} times laid out", state.visits_serial - readings, state.serial - layouts);
    say("a refresh, look to layout", all.iter().map(|a| a.0).collect());
    say("of it the window's thread", all.iter().map(|a| a.1).collect());
    // A visit that ends: this one has to be read by every version.
    friends("UPDATE stays SET seconds = seconds + 1 WHERE start_at = (SELECT max(start_at) FROM stays)");
    let ended = one(&mut state, 21);
    println!("a visit that ends: {:.1} ms, of the window's thread {:.1} ms", ended.0, ended.1);
}
