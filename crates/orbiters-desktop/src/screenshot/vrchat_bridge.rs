//! `--only settings-experimental…`: Settings' Experimental section where the add-on is not included, and as everybody else sees
//! it (not at all); where it is, as the owner sees it ([`integrated`]: off, running with a client and a log, paused, asking).
//! Synthetic: nothing listens, and the token is a stand-in.

use super::{Page, Scenario};
use crate::addon::front_door::clients::{Client, ClientStatus, Old, Registration};
use crate::addon::shown::{Part, Status};
use crate::state::{AccountState, Snapshot};

#[cfg(feature = "bridge")]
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
    #[cfg(feature = "bridge")]
    integrated::append(scenarios, &base);

    // A build without it: an account that has it is told so; with something left of it on this computer, what can be done.
    let mut absent = base.clone();
    absent.bridge = Status { part: Part::NotIncluded, allowed: true, ..Default::default() };
    scenarios.push(scenario("settings-experimental-absent", absent));
    let mut left = base.clone();
    left.settings.experimental.vrchat_bridge = true;
    left.bridge = Status {
        part: Part::NotIncluded,
        listening: true,
        saved: true,
        clients: vec![client(Client::ClaudeCode, Registration::Added), ClientStatus { note: None, ..client(Client::Codex, Registration::Outdated(Old::Token)) }],
        ..Default::default()
    };
    scenarios.push(scenario("settings-experimental-absent-added", left));
    // Off, whoever is signed in: what an agent still has of it can be taken away.
    let mut off = base.clone();
    off.bridge = Status { part: Part::NotIncluded, saved: true, clients: vec![client(Client::ClaudeCode, Registration::Added)], ..Default::default() };
    scenarios.push(scenario("settings-experimental-absent-off", off));
    let mut unreadable = base.clone();
    unreadable.settings.experimental.vrchat_bridge = true;
    unreadable.bridge = Status {
        part: Part::NotIncluded,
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
