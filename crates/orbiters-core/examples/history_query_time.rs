//! How long the assistant's history questions take on a whole store (batch 1214 step 4): read every recorder's part
//! for a window, merge them, then answer. Prints numbers only, never names or ids.
//!
//! `cargo run -p orbiters-core --release --example history_query_time -- <store.sqlite3>`

use orbiters_core::history_import as hi;
use orbiters_core::history_store::Source as Stored;
use orbiters_core::my_history::{self as mh, Source};
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("a store");
    let conn = hi::reader_at(std::path::Path::new(&path)).expect("the store opens");
    let now = conn
        .query_row("SELECT MAX(start_at) FROM stays", [], |r| r.get::<_, Option<i64>>(0))
        .ok()
        .flatten()
        .unwrap_or(0)
        + 3_600;
    for days in [7_i64, 30, 365, 36_500] {
        let since = now - days * 86_400;
        let mut best = [f64::MAX; 3];
        let mut shown = (0, 0, 0);
        for _ in 0..5 {
            let t = Instant::now();
            let parts: Vec<(Source, mh::Part)> = [(Source::Vrcx, Stored::Vrcx), (Source::Vrcx0, Stored::Vrcx0), (Source::VrcNext, Stored::Vrcnext)]
                .into_iter()
                .map(|(s, st)| (s, hi::part(&conn, st, since)))
                .collect();
            let read = t.elapsed().as_secs_f64();
            let t = Instant::now();
            let h = mh::merge(parts);
            let merged = t.elapsed().as_secs_f64();
            let t = Instant::now();
            let worlds = mh::top_worlds(&h, since, 10);
            let people = mh::top_people(&h, since, 10);
            let (seconds, _) = mh::play_time(&h, since);
            let last = mh::last_visit(&h, "a world nobody visited");
            let asked = t.elapsed().as_secs_f64();
            std::hint::black_box((&worlds, &people, seconds, last));
            best = [best[0].min(read), best[1].min(merged), best[2].min(asked)];
            shown = (h.stays.len(), h.met.len(), h.watched.len());
        }
        println!(
            "last {days:>5} days: {} visits, {} meetings, {} videos; read {:.0} ms, merge {:.0} ms, answers {:.1} ms (best of 5)",
            shown.0,
            shown.1,
            shown.2,
            best[0] * 1e3,
            best[1] * 1e3,
            best[2] * 1e3
        );
    }
}
