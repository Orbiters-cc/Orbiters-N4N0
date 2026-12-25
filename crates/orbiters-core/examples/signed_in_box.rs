//! Fills a sandbox's folders with the history of a person who used the app for years, all of it made up, for the memory
//! bench of the signed-in app (`scripts/signed-in-bench.py`):
//! `cargo run -p orbiters-core --example signed_in_box -- <sandbox folder> <vrchat user id> <friends> <history rows>`.
//! Written through the app's own stores, so that what the app opens is what it would have written itself.

use orbiters_core::friend_journal::{self, Event, Kind};
use orbiters_core::history_store::{self, Source};
use orbiters_core::launcher::Place;
use orbiters_core::social::{self, Entry, Seen, Visit, Way};

fn friend(n: usize) -> String {
    format!("usr_{:08x}-0000-4000-8000-{:012x}", n, n)
}

fn world(n: usize) -> String {
    format!("wrld_{:08x}-0000-4000-8000-{:012x}", n, n)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, account, friends, rows] = args.as_slice() else { anyhow::bail!("signed_in_box <sandbox folder> <vrchat user id> <friends> <history rows>") };
    let (root, friends, rows) = (std::path::absolute(root)?, friends.parse::<usize>()?.max(1), rows.parse::<usize>()?);
    orbiters_core::paths::set_roots(orbiters_core::paths::Roots { config: root.join("config"), local_data: root.join("local"), cache: root.join("cache"), documents: root.join("documents") })?;
    let now = orbiters_core::launcher_seen::now();
    std::fs::create_dir_all(root.join("config").join("social"))?;

    let mut conn = history_store::open(&history_store::file(account))?;
    // Presence of every friend over two years and a half, from another recorder, as an import leaves it.
    history_store::synthetic(&mut conn, account, friends, 900, now, Source::Vrcx)?;
    // The person's own history: a third each of the worlds, the people met there and the avatars worn.
    let tx = conn.transaction()?;
    let source = Source::Vrcx as i64;
    for n in 0..rows / 3 {
        let at = now - (n as i64) * 2_400;
        tx.execute("INSERT OR REPLACE INTO stays (start_at, world, source, seconds, name, instance) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", (at, world(n % 900), source, 1_800, format!("Made-up World {}", n % 900), format!("{}~region(eu)", 10_000 + n % 80_000)))?;
        let user = history_store::user_idx(&tx, &friend(n % friends))?;
        tx.execute("INSERT OR REPLACE INTO met (user_idx, start_at, source, seconds, name) VALUES (?1, ?2, ?3, ?4, ?5)", (user, at, source, 1_500, format!("Invented Person {}", n % friends)))?;
        tx.execute("INSERT OR REPLACE INTO worn (avatar, at, source, seconds, name) VALUES (?1, ?2, ?3, ?4, ?5)", (format!("avtr_{:08x}-0000-4000-8000-{:012x}", n % 200, n % 200), at, source, 1_800, format!("Paper Fox {}", n % 200)))?;
    }
    tx.commit()?;
    let events: Vec<Event> = (0..4_000)
        .map(|n| Event { a: format!("{}:{}~region(eu)", world(n % 900), 10_000 + n), b: format!("Made-up World {}", n % 900), ..Event::new(&friend(n % friends), &format!("Invented Person {}", n % friends), (now - n as i64 * 600) * 1_000, if n % 2 == 0 { Kind::Moved } else { Kind::Online }) })
        .collect();
    friend_journal::keep(&mut conn, &events, now * 1_000)?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;

    // Conversations with 40 friends, and where everyone was seen last.
    let mut log = social::Log::new(account);
    for f in 0..friends {
        for n in 0..if f < 40 { 60 } else { 2 } {
            let kind = match n % 3 {
                0 => social::Kind::Message { text: format!("Message {n}: see you in the small world with the lake tonight?") },
                1 => social::Kind::Boop { emoji: None },
                _ => social::Kind::Invite { world: format!("Made-up World {n}"), location: format!("{}:{}~region(eu)", world(n), 10_000 + n), message: "Come over".into(), photo: None },
            };
            log.add(&friend(f), Entry { id: format!("orb-{f}-{n}"), at: now - 86_400 * 30 + n as i64 * 40_000 + f as i64, way: if n % 2 == 0 { Way::In } else { Way::Out }, kind });
        }
        for n in 0..20 {
            let place = Place { world_id: world(n * 7 % 900), world_name: format!("Made-up World {}", n * 7 % 900), world_picture: String::new(), instance_id: format!("{}~region(eu)", 10_000 + n), access: orbiters_core::launcher::InstanceAccess::Public, region: "eu".into() };
            log.saw(&friend(f), Visit { at: now - 86_400 * 20 + n as i64 * 80_000, place, together: n % 4 == 0, seen: Seen::List });
        }
    }
    social::save(&social::file(account), &log)?;
    println!("{} history rows, {} people in the conversations' file", rows / 3 * 3, log.entries.len());
    Ok(())
}
