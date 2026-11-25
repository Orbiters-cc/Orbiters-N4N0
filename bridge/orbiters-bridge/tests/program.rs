//! The program itself, as the app starts it: its standard input and output are the app's, and it ends with them. Off in Settings all
//! along: it hears no keyboard, starts no guard and looks for no game.

use orbiters_addon::host::fake::Fake;
use orbiters_addon::host::Authority;
use orbiters_addon::shown::Said;
use orbiters_addon::wire::app::{self, Hears, Link, NotMet};
use orbiters_addon::wire::McpAsk;
use serde_json::json;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const OFF: Authority = Authority { revision: 1, withdrawn: 0, epoch: Some(1), allowed: true, asked: true, enabled: false, paused: false };

#[derive(Default)]
struct Heard {
    said: Mutex<Vec<Said>>,
    over: AtomicBool,
}

impl Hears for Heard {
    fn said(&self, said: Said) {
        self.said.lock().unwrap().push(said);
    }
    fn over(&self) {
        self.over.store(true, Ordering::SeqCst);
    }
    fn stuck(&self) {}
}

fn started() -> Child {
    Command::new(env!("CARGO_BIN_EXE_orbiters-bridge")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap()
}

fn met(child: &mut Child) -> (Result<Link, NotMet>, Arc<Fake>, Arc<Heard>) {
    let (host, heard): (Arc<Fake>, Arc<Heard>) = Default::default();
    *host.authority.lock().unwrap() = OFF;
    let link = app::meet(Box::new(child.stdout.take().unwrap()), Box::new(child.stdin.take().unwrap()), "a test's secret", "0.0.0", host.clone(), heard.clone());
    (link, host, heard)
}

fn ended(child: &mut Child, within: Duration) -> Option<std::process::ExitStatus> {
    let begun = Instant::now();
    loop {
        match child.try_wait().unwrap() {
            Some(status) => return Some(status),
            None if begun.elapsed() > within => {
                let _ = child.kill();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[test]
fn it_serves_the_app_that_started_it_and_ends_with_it() {
    for by in ["quit", "closed"] {
        let mut child = started();
        let (link, host, heard) = met(&mut child);
        let link = link.expect("it answers");
        let begun = Instant::now();
        while heard.said.lock().unwrap().is_empty() && begun.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let said = heard.said.lock().unwrap().last().cloned().expect("it says where it stands");
        assert!(!said.open && said.problem.is_none(), "{said:?}");
        // Its tools are listed, and nothing is done.
        let tools = link.mcp(McpAsk::Tools, None).unwrap();
        assert!(tools.as_array().unwrap().iter().any(|t| t["name"] == "go_to_world"), "{tools}");
        assert!(link.mcp(McpAsk::Resource { uri: Some("bridge://guide".into()) }, None).unwrap().to_string().contains("get_state"));
        let called = link.mcp(McpAsk::Call { name: "go_to_world".into(), arguments: json!({ "world_id": "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b" }) }, None).unwrap();
        assert_eq!(called["structuredContent"]["code"], "bridge_closed", "{called}");
        assert!(host.asked.lock().unwrap().iter().all(|a| !["create_private_instance", "start_game"].contains(&a.as_str())), "{:?}", host.asked.lock().unwrap());
        if by == "quit" {
            link.quit();
        }
        drop(link);
        assert!(ended(&mut child, Duration::from_secs(4)).is_some_and(|s| s.success()), "{by}: it ends");
        assert!(heard.over.load(Ordering::SeqCst) || by == "closed", "{by}");
    }
}

/// Started by nobody that is the app, it ends and does nothing.
#[test]
fn it_is_nothing_by_itself() {
    let mut child = started();
    drop(child.stdin.take());
    assert!(ended(&mut child, Duration::from_secs(10)).is_some_and(|s| !s.success()), "nobody there");
    let mut child = started();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n").unwrap();
    drop(child.stdin.take());
    assert!(ended(&mut child, Duration::from_secs(10)).is_some_and(|s| !s.success()), "no client's server either");
    let mut child = Command::new(env!("CARGO_BIN_EXE_orbiters-bridge")).arg("--something").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    assert!(ended(&mut child, Duration::from_secs(10)).is_some_and(|s| !s.success()), "another argument");
}
