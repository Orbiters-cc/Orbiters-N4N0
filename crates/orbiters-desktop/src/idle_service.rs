//! `orbiters-desktop --idle-service [--seconds <s>] [--settle <s>]` counts what wakes the tray service while nothing
//! happens: no VRChat, no SteamVR, nobody signed in, no window (review 1124, XCT-23). It runs the service's own threads
//! (`Controller::start_idle_service`, the bridge's keeper, `Service`'s keepers) over private folders, and after `--settle` seconds reads
//! how often each thread of this process was switched to over `--seconds` (Windows' and Linux' context switch counts).
//! Rescheduling within work also increments that count. The service's loop counters measure returns from waits separately.
//! The report includes CPU time and the number of snapshots published.
//!
//! It uses private paths and ephemeral loopback sockets, skips the fixed world-feedback port, and refuses to run beside VRChat or
//! SteamVR, which are not an idle computer. What it does not have: an account signed in (the event streams and the account's
//! own looks), mDNS (it would raise Windows' firewall prompt), the tray's message loop, and the capture worker's two reading
//! threads when the worker is not beside this program.

use crate::controller::Controller;
use crate::ipc::Endpoint;
use crate::mailbox::Mailbox;
use crate::service::Service;
use crate::threads::{this_thread, threads};
use orbiters_core::settings::Settings;
use std::net::TcpListener;
use std::time::Duration;

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let number = |flag: &str, or: u64| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()).unwrap_or(or);
    let (seconds, settle) = (number("--seconds", 60).max(1), number("--settle", 30));
    // mDNS binds every interface, and Windows' firewall asks the person about each new program that does.
    std::env::set_var("ORBITERS_NO_NETWORK_LISTENING", "1");
    crate::children::require_idle_host()?;
    let mut settings = Settings::default();
    // Nothing is sent anywhere, whatever was noted.
    settings.usage.enabled = false;
    let ctl = Controller::new(settings);
    ctl.start_idle_service();
    ctl.start_updating();
    ctl.start_bridge();
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = Endpoint { port: listener.local_addr()?.port(), token: uuid::Uuid::new_v4().simple().to_string() };
    let service = Service::around(ctl.clone(), endpoint, std::env::current_exe()?);
    service.accept(listener)?;
    service.keep()?;
    // As the tray's menu follows the capture.
    let mailbox = Mailbox::watching(|s| s.is_capturing());
    ctl.subscribe(mailbox.clone());
    std::thread::Builder::new().name("tray-watch".into()).spawn(move || while mailbox.take().is_some() {})?;

    std::thread::sleep(Duration::from_secs(settle));
    let (before, published, turns_before) = (threads(), ctl.publishes(), ctl.wake_ups());
    std::thread::sleep(Duration::from_secs(seconds));
    let (after, published, turns_after) = (threads(), ctl.publishes() - published, ctl.wake_ups());
    let this = this_thread();
    let a_minute = |n: u64| n as f64 * 60.0 / seconds as f64;
    let mut rows: Vec<(String, u64, u64)> = after
        .iter()
        .filter(|(id, _)| **id != this)
        .map(|(id, now)| {
            let was = before.get(id);
            (now.name.clone(), now.switches - was.map_or(0, |w| w.switches), now.cpu - was.map_or(0, |w| w.cpu))
        })
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let (total, cpu) = rows.iter().fold((0, 0), |(n, c), r| (n + r.1, c + r.2));
    println!("{:<28} {:>14} {:>12}", "thread", "switches/min", "cpu ms/min");
    for (name, n, cpu) in &rows {
        println!("{:<28} {:>14.1} {:>12.2}", if name.is_empty() { "(no name)" } else { name }, a_minute(*n), a_minute(*cpu) / 1e4);
    }
    println!("{} threads, {} asleep all along", rows.len(), rows.iter().filter(|r| r.1 == 0).count());
    println!("{:.1} context switches a minute, {:.2} ms of processor, {:.1} publishes", a_minute(total), a_minute(cpu) / 1e4, a_minute(published));
    let turns: Vec<_> = turns_after.into_iter().filter_map(|(name, n)| {
        let n = n.saturating_sub(turns_before.get(name).copied().unwrap_or(0));
        (n > 0).then_some((name, n))
    }).collect();
    let (points, each) = ctl.recording_cost();
    println!("{points} points of the recording since the start, {:.2} ms each", each.as_secs_f64() * 1e3);
    println!("{:.1} controller loop turns a minute: {turns:?}", a_minute(turns.iter().map(|(_, n)| n).sum()));
    ctl.shutdown();
    crate::children::require_idle_host()
}
