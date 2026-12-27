//! Which of the account's flows came from Orbiters (shared by a friend, opened by a link, added from the store), or were shared there by
//! the person (batch 1239): kept beside the flows, in the account's store on this computer. The page asks Orbiters itself, as the member it
//! shows; the service keeps what became of it, and hears of what friends share (`shared_inbox.rs`).

use super::Controller;
use crate::automations_view::{Came, Old, Own};
use orbiters_core::automation_store::Connection;
use orbiters_core::history_store::{meta, set_meta};
use orbiters_core::locks::*;
use orbiters_n4n0_core::flows::{Flow, FLOWS_MOST};

pub(super) const CAME: &str = "flow_came"; // i18n: not shown (a store's key)
/// The most that is kept of it: every flow, rule and alert an account can have.
const CAME_MOST: usize = 3 * FLOWS_MOST;

/// What the store keeps, without that of flows that are gone. One that does not read costs itself.
pub(super) fn came(conn: &Connection, flows: &[Flow]) -> Vec<Came> {
    let all: Vec<serde_json::Value> = meta(conn, CAME).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
    let there = |c: &Came| match c.own {
        Own::Flow(id) => flows.iter().any(|f| f.id == id && f.made_at == c.made_at),
        Own::Rule(_) | Own::Watch(_) => true,
    };
    all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).filter(there).collect()
}

impl Controller {
    /// `came` is so of its flow, instead of what was.
    pub(super) fn came(&self, mut came: Came) -> Result<(), String> {
        let _one = self.flow_writes.locked();
        let s = self.view();
        let st = &s.automations;
        came.made_at = match came.own {
            // Gone meanwhile: nothing to keep it for.
            Own::Flow(id) => match st.flows.iter().find(|f| f.id == id) { Some(f) => f.made_at, None => return Ok(()) },
            Own::Rule(id) => st.rules.iter().find(|r| r.id == id).map_or(0, |r| r.made_at),
            Own::Watch(_) => 0,
        };
        let mut all: Vec<Came> = st.came.iter().filter(|c| c.own != came.own).cloned().collect();
        all.push(came);
        self.came_kept(st.account.as_deref(), all)
    }

    /// The flow `id` took the place of `old`: what that was on Orbiters, it is.
    pub(super) fn came_moves(&self, old: Old, id: u64) {
        let old = match old {
            Old::Rule(id) => Own::Rule(id),
            Old::Watch(id) => Own::Watch(id),
        };
        let found = self.view().automations.came.iter().find(|c| c.own == old).cloned();
        if let Some(came) = found {
            // (It could not be kept: the log says so, and the flow is there all the same.)
            let _ = self.came(Came { own: Own::Flow(id), ..came });
        }
    }

    fn came_kept(&self, account: Option<&str>, mut all: Vec<Came>) -> Result<(), String> {
        let excess = all.len().saturating_sub(CAME_MOST);
        all.drain(..excess);
        {
            let rt = self.automations.locked();
            let conn = rt.conn.as_ref().filter(|_| rt.account.as_deref() == account);
            let kept = conn.is_some_and(|c| set_meta(c, CAME, &serde_json::to_string(&all).unwrap_or_default()).is_ok());
            if !kept {
                orbiters_core::log_warn!("flows: where one came from was not saved"); // i18n: not shown (the log)
                return Err(Self::not_saved());
            }
        }
        self.update(|s| {
            if s.automations.account.as_deref() == account {
                s.automations.came = all;
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automations_view::Command;
    use orbiters_n4n0_core::automations::SetBy;
    use orbiters_n4n0_core::flows::{Start, Step};

    fn came_as(own: Own) -> Came {
        Came { own, made_at: 0, document: "6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10".into(), release: 2, at: 0, mine: false, asset: Some(41), by: "Pixel Fox".into(), was: Box::new(Flow::new(Start::Press, vec![Step::Picture])) }
    }

    #[test]
    fn where_a_flow_came_from_is_kept_with_it_and_not_for_another_of_its_number() {
        let conn = super::super::automations::open_store_for_tests("usr_00000000-0000-4000-8000-00000000ca3e");
        let flow = Flow { id: 3, made_at: 50, ..Flow::new(Start::Press, vec![Step::Picture]) };
        let mut kept = came_as(Own::Flow(3));
        kept.made_at = 50;
        let rows = serde_json::json!([kept, { "own": "strange" }, came_as(Own::Flow(9)), came_as(Own::Rule(1))]);
        set_meta(&conn, CAME, &rows.to_string()).unwrap();
        assert_eq!(came(&conn, std::slice::from_ref(&flow)).iter().map(|c| c.own).collect::<Vec<_>>(), [Own::Flow(3), Own::Rule(1)]);
        assert_eq!(came(&conn, &[Flow { made_at: 90, ..flow.clone() }]).len(), 1, "made later under the same number");
        assert!(!kept.changed(&Flow { name: "Mine".into(), on: true, ..flow.clone() }));
        assert!(kept.changed(&Flow { steps: vec![Step::Invite], ..flow }));
    }

    #[test]
    fn nothing_is_kept_without_the_account_or_the_flow() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        assert!(ctl.automations_do(Command::Came { came: came_as(Own::Flow(1)) }, SetBy::Me).is_err(), "nobody signed in");
        assert!(ctl.came(came_as(Own::Flow(1))).is_ok(), "gone meanwhile");
        assert!(ctl.view().automations.came.is_empty());
    }
}
