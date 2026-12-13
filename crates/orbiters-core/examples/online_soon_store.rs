//! Who might come online soon, as the assistant's tool reckons it, from an account's history store as the app wrote it
//! (batch 1214 step 4's live check on a stand-in sandbox). Prints each person's chances and evidence.
//!
//! `cargo run -p orbiters-core --example online_soon_store -- <history-….sqlite3> <account> <person id>…`

use orbiters_core::history_store::Reader;
use orbiters_core::online_soon as os;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("a store");
    let account = args.next().expect("the account");
    let people: Vec<String> = args.collect();
    let now = orbiters_core::visited::now() as i64;
    let offset = orbiters_core::presence_history::local_offsets(now);
    let t = std::time::Instant::now();
    let mut reader = Reader::open(std::path::Path::new(&path), &account).expect("the store opens");
    for id in &people {
        let raw = reader.raw(id, now).expect("read");
        let habit = os::learn(&raw.friend_sessions, &raw.friend_observed, now, &offset);
        let usual = habit.usual_start().map_or_else(String::new, |(slot, share)| format!(", usually starts slot {slot} ({:.0} %)", share * 100.0));
        println!(
            "{id}: {} sessions; within 1 h {:.0} %, within 3 h {:.0} %, evidence {}{usual}",
            raw.friend_sessions.len(),
            habit.chance(now, 3_600, &offset) * 100.0,
            habit.chance(now, 3 * 3_600, &offset) * 100.0,
            os::evidence(&habit)
        );
    }
    println!("{} people in {} ms", people.len(), t.elapsed().as_millis());
}
