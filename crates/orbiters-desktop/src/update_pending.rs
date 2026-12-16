//! Immediate frame-0 UI feedback for app self-update buttons (batch 1220 item 1).
//!
//! Clicking "Update", "Restart to update", "Restart now", "Look now", or "Install Stable now"
//! sends an IPC action to the service, which may take ~1–2 s to hash the setup executable or
//! reach the update feed before a new snapshot arrives. Storing the pending action in egui's
//! context temp data lets both the sidebar Update pill and Settings › About transition on the
//! click frame itself, and cleanly roll back once the service acknowledges, fails, or times out.

use crate::state::{UpdateState, UpdateStatus};
use egui::{Context, Id};
use std::time::{Duration, Instant};

/// Safety timeout if the service never acknowledges an immediate restart (e.g. sandbox or dropped IPC).
const RESTART_TIMEOUT: Duration = Duration::from_secs(10);
/// Safety timeout for quick actions (check / defer / install stable).
const QUICK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingUpdate {
    Restarting { version: String, since: Instant },
    Deferring { version: String, since: Instant },
    Checking { since: Instant, checked_before: Option<u64> },
    InstallingStable { since: Instant },
}

fn id() -> Id {
    Id::unique("orbiters-update-pending")
}

fn set(ctx: &Context, pending: PendingUpdate) {
    ctx.data_mut(|d| d.insert_temp(id(), pending));
    ctx.request_repaint();
}

pub fn clear(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<PendingUpdate>(id()));
}

pub fn begin_restart(ctx: &Context, version: impl Into<String>) {
    set(ctx, PendingUpdate::Restarting { version: version.into(), since: Instant::now() });
}

pub fn begin_defer(ctx: &Context, version: impl Into<String>) {
    set(ctx, PendingUpdate::Deferring { version: version.into(), since: Instant::now() });
}

pub fn begin_check(ctx: &Context, checked_before: Option<u64>) {
    set(ctx, PendingUpdate::Checking { since: Instant::now(), checked_before });
}

pub fn begin_install_stable(ctx: &Context) {
    set(ctx, PendingUpdate::InstallingStable { since: Instant::now() });
}

/// Reconciles any locally pending update action against the latest service `status`.
/// Clears itself as soon as the service confirms the transition (so server rollback works cleanly),
/// rejects it, changes to a different state, or exceeds its safety timeout.
pub fn effective(ctx: &Context, status: &UpdateStatus) -> Option<PendingUpdate> {
    let pending = ctx.data(|d| d.get_temp::<PendingUpdate>(id()))?;
    let still_pending = match &pending {
        PendingUpdate::Restarting { version, since } => {
            since.elapsed() < RESTART_TIMEOUT
                && !status.restart_when_idle
                && matches!(&status.state, UpdateState::Ready { version: v, blocked: false, .. } if v == version)
        }
        PendingUpdate::Deferring { version, since } => {
            since.elapsed() < QUICK_TIMEOUT
                && !status.restart_when_idle
                && matches!(&status.state, UpdateState::Ready { version: v, .. } if v == version)
        }
        PendingUpdate::Checking { since, checked_before } => {
            since.elapsed() < QUICK_TIMEOUT
                && status.checked == *checked_before
                && matches!(status.state, UpdateState::Idle | UpdateState::Failed { .. })
        }
        PendingUpdate::InstallingStable { since } => {
            since.elapsed() < QUICK_TIMEOUT
                && status.stable_refused.is_none()
                && matches!(status.state, UpdateState::Idle | UpdateState::Failed { .. } | UpdateState::Ready { older: false, .. })
        }
    };
    if !still_pending {
        clear(ctx);
        return None;
    }
    let timeout = match &pending {
        PendingUpdate::Restarting { .. } => RESTART_TIMEOUT,
        _ => QUICK_TIMEOUT,
    };
    let since = match &pending {
        PendingUpdate::Restarting { since, .. }
        | PendingUpdate::Deferring { since, .. }
        | PendingUpdate::Checking { since, .. }
        | PendingUpdate::InstallingStable { since } => *since,
    };
    ctx.request_repaint_after(timeout.saturating_sub(since.elapsed()));
    Some(pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(version: &str, blocked: bool) -> UpdateStatus {
        UpdateStatus {
            enabled: true,
            state: UpdateState::Ready { version: version.into(), notes: String::new(), older: false, blocked },
            ..Default::default()
        }
    }

    #[test]
    fn restart_pending_starts_immediately_and_hands_off_to_server_or_rolls_back() {
        let ctx = Context::default();
        let st = ready("0.3.16", false);
        assert!(effective(&ctx, &st).is_none());

        begin_restart(&ctx, "0.3.16");
        assert!(matches!(effective(&ctx, &st), Some(PendingUpdate::Restarting { ref version, .. }) if version == "0.3.16"));

        // Server confirms Restarting: local pending clears so server state drives UI and rollback.
        let restarting = UpdateStatus {
            enabled: true,
            state: UpdateState::Restarting { version: "0.3.16".into(), notes: String::new(), older: false },
            ..Default::default()
        };
        assert!(effective(&ctx, &restarting).is_none());
        // If server later rolls back to Ready on error, UI is no longer stuck in pending.
        assert!(effective(&ctx, &st).is_none());

        // If Windows blocks setup directly without intermediate Restarting snapshot, pending clears immediately.
        begin_restart(&ctx, "0.3.16");
        assert!(effective(&ctx, &ready("0.3.16", true)).is_none());

        // If server reports failure, pending clears immediately.
        begin_restart(&ctx, "0.3.16");
        let failed = UpdateStatus { enabled: true, state: UpdateState::Failed { message: "damaged".into() }, ..Default::default() };
        assert!(effective(&ctx, &failed).is_none());
    }

    #[test]
    fn check_and_defer_pending_clear_when_server_updates() {
        let ctx = Context::default();
        let idle = UpdateStatus { enabled: true, checked: Some(100), state: UpdateState::Idle, ..Default::default() };
        begin_check(&ctx, idle.checked);
        assert!(matches!(effective(&ctx, &idle), Some(PendingUpdate::Checking { .. })));

        // Server transitions to Checking -> hands off cleanly.
        let checking = UpdateStatus { enabled: true, checked: Some(100), state: UpdateState::Checking, ..Default::default() };
        assert!(effective(&ctx, &checking).is_none());

        // Check completed too fast to observe Checking, checked timestamp bumped -> clears.
        begin_check(&ctx, Some(100));
        let checked = UpdateStatus { enabled: true, checked: Some(105), state: UpdateState::Idle, ..Default::default() };
        assert!(effective(&ctx, &checked).is_none());

        // Deferring clears as soon as restart_when_idle becomes true.
        let mut st = ready("0.3.16", false);
        begin_defer(&ctx, "0.3.16");
        assert!(matches!(effective(&ctx, &st), Some(PendingUpdate::Deferring { .. })));
        st.restart_when_idle = true;
        assert!(effective(&ctx, &st).is_none());
    }
}
