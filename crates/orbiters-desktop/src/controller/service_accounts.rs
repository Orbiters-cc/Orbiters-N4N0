//! Which VRChat accounts are service accounts (batch 1205, `orbiters_core::service_accounts`): Orbiters' public list read at
//! the start and every hour (five minutes after no answer), for the environment in use, and kept on this computer so a
//! start offline or signed out has it; Orbiters' and Furality's accounts are built in until a list was ever read. A change
//! sorts Home's list again at once (`launcher_feed::regroup`): the window, the overlay and N4N0 read its sections.
//! Asked from the friends list's own thread ([`super::Controller::launcher_tick`]), on a thread of its own so a slow answer
//! never holds the list.

use orbiters_core::locks::*;
use super::Shared;
use orbiters_core::account::{Api, Server};
use orbiters_core::service_accounts as service;
use std::time::Instant;

/// What is known of the list's reads.
#[derive(Debug, Default)]
pub(super) struct Runtime {
    /// The environment the list in force is of.
    server: Option<Server>,
    /// A read is under way.
    asking: bool,
    /// When to read again.
    next: Option<Instant>,
}

impl super::Controller {
    /// Follows the environment's kept list and reads Orbiters' when it is time to. Never in tests (no request leaves them).
    pub(super) fn service_accounts_tick(self: &Shared) {
        if cfg!(test) {
            return;
        }
        let server = Server::current();
        let file = service::file_in(&orbiters_core::paths::config_dir(), server);
        let moved = {
            let mut rt = self.service_accounts.locked();
            let moved = rt.server != Some(server);
            if moved {
                rt.server = Some(server);
                rt.next = None;
            }
            moved
        };
        if moved && service::follow_kept(&file) {
            self.regroup_launcher();
        }
        {
            let mut rt = self.service_accounts.locked();
            if rt.asking || rt.next.is_some_and(|at| Instant::now() < at) {
                return;
            }
            rt.asking = true;
        }
        let weak = std::sync::Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("service-accounts".into()).spawn(move || {
            let answer = service::refresh(&Api::new(server), &file);
            let Some(ctl) = weak.upgrade() else { return };
            {
                let mut rt = ctl.service_accounts.locked();
                rt.asking = false;
                // An answer for an environment left meanwhile is kept for it, and read again for the new one.
                rt.next = Some(Instant::now() + if answer.is_ok() { service::ASK_EVERY } else { service::ASK_AGAIN });
                if rt.server != Some(server) {
                    rt.next = None;
                    return;
                }
            }
            match answer {
                Ok(true) => {
                    orbiters_core::log_info!("service accounts: {n} now", n = service::current().len()); // i18n: not shown (a log line)
                    ctl.regroup_launcher();
                }
                Ok(false) => {}
                Err(e) => orbiters_core::log_info!("service accounts: Orbiters' list was not read ({e}); the one in force stays", e = e), // i18n: not shown (a log line)
            }
        });
        if spawned.is_err() {
            self.service_accounts.locked().asking = false;
        }
    }
}
