//! `--only settings-experimental…`: Settings' Experimental section where the add-on is not included, and as everybody else sees
//! it (not at all); where it is, as the owner sees it ([`integrated`]: off, running with a client and a log, paused, asking).
//! Synthetic: nothing listens, and the token is a stand-in.

use super::{Page, Scenario};
use crate::addon::front_door::clients::{Client, ClientStatus, Old, Registration};
use crate::addon::shown::{Part, Status};
use crate::state::{AccountState, Snapshot};

mod integrated;

fn client(client: Client, registration: Registration) -> ClientStatus {
    ClientStatus { client, registration, busy: false, note: None, failed: false }
}

fn scenario(name: &'static str, snapshot: Snapshot) -> Scenario {
    Scenario {
        name,
        page: Page::Settings,
        snapshot,
        frames: 90,
        splash: false,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.account.state = AccountState::SignedIn { username: "SampleMember".into() };
    integrated::append(scenarios, &base);

    // None installed: an account that may have one is told whether there is one; with something left of one here, what can be done.
    let mut absent = base.clone();
    absent.bridge = Status { part: Part::None, allowed: true, ..Default::default() };
    scenarios.push(scenario("settings-experimental-absent", absent));
    for (name, part, failed) in [
        ("settings-experimental-unknown", Part::Unknown, None),
        ("settings-experimental-offered", Part::Offered { version: "1.2.0".into(), bytes: 18_400_000 }, Some("It could not be fetched, or what came was not it.")),
        ("settings-experimental-getting", Part::Getting { version: "1.2.0".into(), bytes: 7_000_000, of: 18_400_000 }, None),
        ("settings-experimental-refused", Part::None, Some("What Orbiters offered is not signed as Orbiters signs the add-on, or was changed since: it is not installed.")),
    ] {
        let mut shot = base.clone();
        shot.bridge = Status { part, install_failed: failed.map(str::to_string), allowed: true, ..Default::default() };
        scenarios.push(scenario(name, shot));
    }
    let mut left = base.clone();
    left.settings.experimental.vrchat_bridge = true;
    left.bridge = Status {
        part: Part::None,
        listening: true,
        saved: true,
        clients: vec![client(Client::ClaudeCode, Registration::Added), ClientStatus { note: None, ..client(Client::Codex, Registration::Outdated(Old::Token)) }],
        ..Default::default()
    };
    scenarios.push(scenario("settings-experimental-absent-added", left));
    // Off, whoever is signed in: what an agent still has of it can be taken away.
    let mut off = base.clone();
    off.bridge = Status { part: Part::None, saved: true, clients: vec![client(Client::ClaudeCode, Registration::Added)], ..Default::default() };
    scenarios.push(scenario("settings-experimental-absent-off", off));
    let mut unreadable = base.clone();
    unreadable.settings.experimental.vrchat_bridge = true;
    unreadable.bridge = Status {
        part: Part::None,
        allowed: true,
        keys_unreadable: true,
        problem: Some("The bridge's keys could not be read (made-up error), so it stays closed until they can be, or until you reset the token.".into()),
        ..Default::default()
    };
    scenarios.push(scenario("settings-experimental-absent-unreadable", unreadable));

    // Anybody else: even with the setting on in their file, there is no section, as the server did not say yes.
    let mut member = base;
    member.settings.experimental.vrchat_bridge = true;
    member.bridge = Status::default();
    scenarios.push(scenario("settings-experimental-member", member));
}
