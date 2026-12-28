//! What the friends' graph takes over from VRCX, VRCX-0 and VRCNext (`orbiters_core::friend_graph::theirs`), tried on COPIES of theirs:
//!
//! `cargo run --release -p orbiters-core --example friend_graph_check -- <folder> <usr_…>`
//!
//! `<folder>` has `friend-graph-trial` in its name and the copies in it as they lie under Roaming, whichever there are:
//! `VRCX/VRCX.sqlite3`, `VRCX-0/VRCX-0.sqlite3` (each with its `-wal`), `VRCNext/settings.json`, `VRCNext/VRCNData.db`,
//! `VRCNext/<usr_…>_VRCNData.db`, `VRCNext/Caches/mutual_cache.json` and the names of the folders in `VRCNext/Accounts`, if there are any.
//! `<usr_…>` is the account. The friends are those the copies name. It prints how many and how old, never a name, an id or a path.

use orbiters_core::friend_graph::{theirs::{Places, Why}, Record, BUDGET};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

fn say(what: &str, records: &[Record], friends: &HashSet<String>, now: i64, ms: u128) {
    let days = |at: i64| (now - at) / 86_400;
    let count = |of: &dyn Fn(&Record) -> bool| records.iter().filter(|r| of(r)).count();
    let dated = |r: &Record| r.1 > 0;
    println!("{what}: {} of {} friends, in {ms} ms", records.len(), friends.len());
    println!("  who knows whom {}, nobody in common {}, not shared {}", count(&|r| !r.2.refused && !r.2.with.is_empty()), count(&|r| !r.2.refused && r.2.with.is_empty()), count(&|r| r.2.refused));
    println!("  links named: {}", records.iter().map(|r| r.2.with.len()).sum::<usize>());
    let ages: Vec<String> = [(0, 7), (7, 30), (30, 90), (90, 180), (180, 365), (365, i64::MAX)].into_iter().map(|(from, to)| {
        let n = count(&|r| dated(r) && (from..to).contains(&days(r.1)));
        if to == i64::MAX { format!("over {from} days: {n}") } else { format!("{from} to {to} days: {n}") }
    }).collect();
    println!("  {}, no date: {}", ages.join(", "), count(&|r| !dated(r)));
    println!("  to be read again: {}", count(&|r| now - r.1 >= if r.2.refused { BUDGET.failed_again } else { BUDGET.fresh_for }));
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, account] = args.as_slice() else { return Err("friend_graph_check <folder of the copies> <usr_…>".into()) };
    let folder = PathBuf::from(folder).canonicalize()?;
    if !folder.to_string_lossy().contains("friend-graph-trial") {
        return Err("only copies, in a folder with friend-graph-trial in its name".into());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64;
    let all = Places::copies_in(&folder);
    let friends = all.friends(account);
    let read = |what: &str, places: &Places| {
        let began = Instant::now();
        let records = places.read(account, &friends, now);
        say(what, &records, &friends, now, began.elapsed().as_millis());
    };
    for one in &all.vrcx {
        read(&format!("{:?}", one.0), &Places { vrcx: vec![one.clone()], vrcnext: None });
    }
    if let Some(dir) = &all.vrcnext {
        read("Vrcnext", &Places { vrcx: Vec::new(), vrcnext: Some(dir.clone()) });
        if let Some((taken, left)) = all.of_vrcnexts_file(account, &friends) {
            println!("  its mutual_cache.json: {} entries, {taken} taken", taken + left.values().sum::<usize>());
            for (why, n) in left {
                let why = match why {
                    Why::AccountNotKnown => "VRCNext does not know this account",
                    Why::NotAFriend => "of somebody who is no friend now",
                    Why::Empty => "empty, as after a failed read",
                    Why::NobodyLeft => "none of its people is a friend now",
                    Why::MayBeAnothers => "several accounts, and it may be another's",
                };
                println!("    left out, {why}: {n}");
            }
        }
    }
    read("All together, the newest of each", &all);
    Ok(())
}
