//! The blocks of the person's own (batch 1239; `orbiters_n4n0_core::flows::mine`), kept beside the flows in the account's store on this
//! computer. A flow holds what they are itself, so this list is what the page offers, and where one is changed for every flow at once: all of
//! them or none, in one write.

use super::flows::PATIENCE;
use super::Controller;
use orbiters_core::automation_store::{self as store, Connection};
use orbiters_core::history_store::meta;
use orbiters_core::locks::*;
use orbiters_core::log_warn;
use orbiters_i18n::tr;
use orbiters_n4n0_core::flows::mine::{self, Mine, MINE_MOST};
use orbiters_n4n0_core::flows::{Flow, Went};
use serde_json::Value;

pub(super) const MINE: &str = "flow_mine"; // i18n: not shown (a store's key)

fn rows(conn: &Connection) -> Vec<Value> {
    meta(conn, MINE).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default()
}

/// Those this version can read; the others stay in the store ([`written`]).
pub(super) fn mine(conn: &Connection) -> Vec<Mine> {
    rows(conn).into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect()
}

/// `all` as they are kept, with those this version cannot read as they were.
fn written(conn: &Connection, all: &[Mine]) -> String {
    let strange = rows(conn).into_iter().filter(|v| serde_json::from_value::<Mine>(v.clone()).is_err());
    let all: Vec<Value> = strange.chain(all.iter().filter_map(|m| serde_json::to_value(m).ok())).collect();
    serde_json::to_string(&all).unwrap_or_default()
}

impl Controller {
    /// A new one, or one changed: with it every flow and every other of theirs that holds it. Refused whole when a flow could not be kept so.
    pub(super) fn mine_keep(&self, mut one: Mine) -> Result<(), String> {
        let writes = self.flow_writes.locked();
        let s = self.view();
        let mut all = s.automations.mine.clone();
        one.name = one.name.trim().to_string();
        // What it holds of the others is as those are now.
        all.iter().filter(|m| m.id != one.id).for_each(|m| drop(mine::put(&mut one.steps, m)));
        one.valid().map_err(str::to_string)?;
        if one.id.is_empty() {
            return Err(Self::not_saved());
        }
        match all.iter().position(|m| m.id == one.id) {
            Some(at) => all[at] = one.clone(),
            None if all.len() >= MINE_MOST => return Err(tr("You have 100 blocks of your own: remove one first").into()),
            None => all.push(one.clone()),
        }
        for other in &mut all {
            if mine::put(&mut other.steps, &one) {
                other.valid().map_err(|why| in_it(&other.name, why))?;
            }
        }
        self.mine_everywhere(all, |f| mine::agree(f, std::slice::from_ref(&one)))?;
        drop(writes);
        self.flows_changed();
        Ok(())
    }

    /// One taken away: where it was, its blocks are.
    pub(super) fn mine_gone(&self, id: &str) -> Result<(), String> {
        let writes = self.flow_writes.locked();
        let mut all = self.view().automations.mine.clone();
        all.retain(|m| m.id != id);
        all.iter_mut().for_each(|m| m.steps = mine::apart(&m.steps, Some(id)));
        self.mine_everywhere(all, |f| {
            let there = mine::uses(f, id);
            if there {
                (f.steps, f.otherwise) = (mine::apart(&f.steps, Some(id)), mine::apart(&f.otherwise, Some(id)));
            }
            there
        })?;
        drop(writes);
        self.flows_changed();
        Ok(())
    }

    /// Those a flow that is being kept came with, and that are not on the list yet. With `flow_writes` held. (With no room for one more it
    /// stays in the flow alone.)
    pub(super) fn mine_came(&self, flow: &Flow) -> Result<(), String> {
        let mut all = self.view().automations.mine.clone();
        let before = all.len();
        for m in mine::held(&flow.steps).into_iter().chain(mine::held(&flow.otherwise)) {
            if all.len() < MINE_MOST && !m.id.is_empty() && !all.iter().any(|a| a.id == m.id) {
                all.push(m);
            }
        }
        if all.len() == before { Ok(()) } else { self.mine_everywhere(all, |_| false) }
    }

    /// Keeps `all`, and every flow that `change` changes, together or not at all. With `flow_writes` held.
    fn mine_everywhere(&self, all: Vec<Mine>, change: impl Fn(&mut Flow) -> bool) -> Result<(), String> {
        let s = self.view();
        let account = s.automations.account.clone();
        let mut changed = Vec::new();
        for flow in &s.automations.flows {
            let mut f = flow.clone();
            if !change(&mut f) {
                continue;
            }
            self.moves_free(f.id).map_err(|why| in_it(&called(&f), &why))?;
            f.valid().map_err(|why| in_it(&called(&f), why))?;
            f.kind = f.needs();
            // What went wrong was the flow as it was.
            f.last = f.last.filter(|l| matches!(l.went, Went::Done));
            changed.push(f);
        }
        {
            let mut rt = self.automations.locked();
            rt.write_waiting(PATIENCE).map_err(|_| Self::not_saved())?;
            let conn = rt.conn.as_ref().filter(|_| rt.account == account).ok_or_else(Self::not_saved)?;
            let put: Vec<(u64, String)> = changed.iter().map(|f| (f.id, serde_json::to_string(f).unwrap_or_default())).collect();
            store::keep_flows(conn, &put, &[], &[(MINE, written(conn, &all))]).map_err(|e| {
                log_warn!("flows: a block of the person's own was not saved ({e})", e = e); // i18n: not shown (the log)
                Self::not_saved()
            })?;
        }
        self.update(|s| {
            if s.automations.account != account {
                return;
            }
            for f in changed {
                if let Some(old) = s.automations.flows.iter_mut().find(|x| x.id == f.id) {
                    *old = f;
                }
            }
            s.automations.mine = all;
        });
        Ok(())
    }
}

fn called(flow: &Flow) -> String {
    match flow.name.trim() {
        "" => orbiters_n4n0_core::flows::plain(&flow.sentence()),
        name => name.into(),
    }
}

/// Why one that is changed cannot be: what is wrong, and where.
fn in_it(name: &str, why: &str) -> String {
    orbiters_i18n::tr!("“{name}” could not run like that: {why}", name = name, why = why)
}

#[cfg(test)]
#[path = "flows_mine_tests.rs"]
mod tests;
