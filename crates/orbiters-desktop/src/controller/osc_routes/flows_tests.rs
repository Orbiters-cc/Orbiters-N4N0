//! OSC in flows between made-up programs over loopback: a message starts a flow, the flow sends one, and the port is let go with it.

use super::super::flows::now_s;
use super::super::flows::tests::{kit, tell, Kit};
use crate::osc_routes_view::Command as Routes;
use super::{Place, Route, State};
use orbiters_core::locks::*;
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows::osc::{Arg, Ear, Heard, Mouth};
use orbiters_n4n0_core::flows::{self, Flow, Goes, Step};
use orbiters_n4n0_core::routes::From;
use rosc::{OscMessage, OscPacket, OscType};
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

struct Port(u16, UdpSocket);

/// A made-up program with a port of its own.
fn program() -> Port {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    Port(socket.local_addr().unwrap().port(), socket)
}

impl Port {
    fn says(&self, to: u16, address: &str, value: OscType) {
        let bytes = rosc::encoder::encode(&OscPacket::Message(OscMessage { addr: address.into(), args: vec![value] })).unwrap();
        self.1.send_to(&bytes, (Ipv4Addr::LOCALHOST, to)).unwrap();
    }

    fn hears(&self, ms: u64) -> Option<OscMessage> {
        self.1.set_read_timeout(Some(Duration::from_millis(ms))).unwrap();
        let mut buf = [0u8; 4_096];
        let n = orbiters_core::osc::hear(&self.1, &mut buf).ok()?;
        orbiters_core::osc::messages_in(&buf[..n]).into_iter().next()
    }
}

/// A port nobody holds, of a range no other test of this program takes from.
fn unheld() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let own = (std::process::id() * 37 % 4_000) as u16;
    std::iter::repeat_with(|| 33_000 + (own + NEXT.fetch_add(1, Ordering::Relaxed)) % 4_000).take(4_000).find(|p| free(*p)).unwrap()
}

fn free(port: u16) -> bool {
    UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
}

fn within(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    f()
}

fn from(port: u16) -> Ear {
    Ear::Port { port: Person::new(&port.to_string(), "Lamp"), others: false }
}

fn to(port: u16) -> Mouth {
    Mouth::Program { program: Person::new(&port.to_string(), "Fan") }
}

fn flow(port: u16, address: &str, is: Heard, steps: Vec<Step>) -> Flow {
    Flow::new(flows::Start::Osc { from: from(port), address: address.into(), is }, steps)
}

fn queued(k: &Kit) -> usize {
    k.ctl.flows.locked().queue.len()
}

#[test]
fn a_message_starts_a_flow_that_sends_one_and_the_port_goes_with_it() {
    let k = kit(80, vec![]);
    let (lamp, fan, port) = (program(), program(), unheld());
    assert!(k.ctl.osc_routes.rt.locked().running.is_none(), "no flow asks: no socket, no thread");
    let send = Step::Osc { to: to(fan.0), address: "/fan/on".into(), values: vec![Arg::Came, Arg::Text { to: "from {value}".into() }] };
    let id = k.on(flow(port, "/lamp/*", Heard::Number { is: Goes::Above { than: 500 } }, vec![send, tell()]));
    k.turn();
    assert!(!free(port), "it listens");
    // The first value is how things are; the second goes above; another address is none of its.
    lamp.says(port, "/lamp/hall", OscType::Float(0.25));
    lamp.says(port, "/door", OscType::Float(0.9));
    assert!(within(5_000, || k.ctl.flows.locked().engine.knows_osc(Some(port), "/lamp/hall")));
    assert_eq!(queued(&k), 0);
    lamp.says(port, "/lamp/hall", OscType::Float(0.75));
    assert!(within(5_000, || queued(&k) == 1));
    k.turn();
    let got = fan.hears(5_000).expect("sent on");
    assert_eq!((got.addr.as_str(), &got.args[..]), ("/fan/on", &[OscType::Float(0.75), OscType::String("from 0.75".into())][..]));
    assert_eq!(k.went().len(), 1, "{:?}", k.went());

    k.ctl.flows_switch(id, false).unwrap();
    k.turn();
    assert!(within(5_000, || free(port)), "off: nothing listens");
}

/// A route and a flow on one port share it, and each goes on without the other.
#[test]
fn a_route_and_a_flow_hear_one_port() {
    let k = kit(81, vec![]);
    let dir = std::env::temp_dir().join(format!("orbiters-flows-osc-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    k.ctl.osc_routes.rt.locked().file = Some(dir.join("osc-routes.json"));
    let (lamp, fan, port) = (program(), program(), unheld());
    let route = Route { only: "/lamp/*".into(), on: true, ..Route::new(From::Port { port, others: false, only: None }, Place::Port { port: fan.0 }) };
    k.ctl.osc_routes_command(Routes::Save { route: Box::new(route), token: 3 });
    let id = k.on(flow(port, "/lamp/on", Heard::Any, vec![tell()]));
    k.turn();
    assert!(k.ctl.view().automations.deaf.is_empty(), "{:?}", k.ctl.view().automations.deaf);
    assert_eq!(k.ctl.view().osc_routes.routes.len(), 1, "the flow's ear is no route on the page");
    lamp.says(port, "/lamp/on", OscType::Bool(true));
    assert!(fan.hears(5_000).is_some() && within(5_000, || queued(&k) == 1));
    k.ctl.flows_switch(id, false).unwrap();
    k.turn();
    lamp.says(port, "/lamp/on", OscType::Bool(false));
    assert!(fan.hears(5_000).is_some(), "the route goes on");
    let route = k.ctl.view().osc_routes.routes[0].route.id;
    k.ctl.osc_routes_command(Routes::Remove(route));
    assert!(within(5_000, || free(port)));
    k.ctl.osc_routes_end();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another program holds the port: the page can say so, and nothing breaks.
#[test]
fn a_port_that_is_taken_is_said() {
    let k = kit(82, vec![]);
    let taken = program();
    let id = k.on(flow(taken.0, "/lamp/on", Heard::Any, vec![tell()]));
    k.turn();
    let deaf = k.ctl.view().automations.deaf.clone();
    assert!(deaf.len() == 1 && deaf[0].0 == taken.0 && !matches!(deaf[0].1, State::Runs { .. }), "{deaf:?}");
    k.ctl.flows_switch(id, false).unwrap();
    k.turn();
    assert!(k.ctl.view().automations.deaf.is_empty());
}

/// Twenty flows, two thousand messages: far less than a two-hundredth of the time a stream of 500 a second leaves (this build is not even
/// optimised; `--nocapture` says how long each takes).
#[test]
fn a_stream_of_messages_costs_little() {
    let k = kit(83, vec![]);
    for i in 0..20u16 {
        k.on(flow(9_010, &format!("/lamp/{i}/*"), Heard::Number { is: Goes::Above { than: 900 } }, vec![tell()]));
    }
    let came: Vec<OscMessage> = (0..2_000).map(|i| OscMessage { addr: format!("/lamp/{}/on", i % 40), args: vec![OscType::Float((i % 80) as f32 / 100.0)] }).collect();
    let now = now_s();
    let wants = { let all = k.ctl.view().automations.flows.clone(); k.ctl.flows.locked().engine.hears(&all, now).len() };
    assert_eq!(wants, 20);
    let since = Instant::now();
    for m in &came {
        k.ctl.flows_heard(Some(9_010), std::slice::from_ref(m));
    }
    let each = since.elapsed() / came.len() as u32;
    println!("a message heard by 20 flows: {each:?}");
    assert_eq!(queued(&k), 0);
    assert!(each < Duration::from_micros(1_000), "{each:?}");
}
