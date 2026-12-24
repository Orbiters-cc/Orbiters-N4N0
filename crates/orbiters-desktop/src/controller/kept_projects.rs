//! "Keep up to date" (batch 1235, `orbiters_projects::keep`): the service looks every half hour, and at once when a switch of it is
//! turned, whether the projects the person asked for have package updates, on a process of its own (`--keep-projects`: the package
//! repositories' listings are tens of megabytes read, which the service would keep). What was done is said where the person is: in the
//! open window, else by a notification of the system. With no project kept this is one small file's date, looked at now and then.
use super::scheduler::{Lane, Step};
use super::Shared;
use orbiters_core::locks::*;
use orbiters_i18n::{tr, tr_n};
use orbiters_projects::keep::{self, Done};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The switches are looked at this often.
const LOOK: Duration = Duration::from_secs(20);
/// A round while its process runs.
const RUNNING: Duration = Duration::from_secs(2);
/// After the app started, its own start first.
const FIRST: Duration = Duration::from_secs(60);
/// Projects named in one notification.
const NAMED: usize = 3;

/// `orbiters-desktop --keep-projects`: one round, then gone. The service says on its input which projects are not this computer's
/// to update now (kept the same on several computers, and another one keeps them): nothing said, none.
pub fn run() -> anyhow::Result<()> {
    orbiters_projects::discovery::low_priority();
    let mut said = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut said)?;
    let not_ours: Vec<PathBuf> = if said.trim().is_empty() { vec![] } else { serde_json::from_str(&said)? };
    let done = keep::run(&not_ours)?;
    if !done.is_empty() {
        let failed = done.iter().filter(|d| d.failed.is_some()).count();
        orbiters_core::log_info!("kept projects: {n} updated, {failed} not", n = done.len() - failed, failed = failed); // i18n: not shown (the log)
    }
    Ok(())
}

/// What a round did, in the person's words: what was updated, then what could not be.
pub(crate) fn says(done: &[Done]) -> Vec<(bool, String)> {
    let mut out = vec![];
    let updated: Vec<&Done> = done.iter().filter(|d| d.failed.is_none()).collect();
    let mut names: Vec<String> = updated.iter().take(NAMED).map(|d| format!("{}: {}", d.name, moved(d))).collect();
    if updated.len() > NAMED {
        names.push(tr_n("and {count} more project", "and {count} more projects", (updated.len() - NAMED) as u64));
    }
    if !names.is_empty() {
        out.push((true, tr!("Updated by itself. {projects}", projects = names.join(" · "))));
    }
    // One that fails again for the same reason was said the first time; its page still says it.
    for d in done.iter().filter(|d| !d.again) {
        if let Some(why) = d.why() {
            out.push((false, tr!("{project} could not be updated by itself: {why}", project = d.name, why = why)));
        }
    }
    out
}

/// `Toolkit 0.5.1 → 0.5.2, Mixer 1.0 → 1.1`.
pub(crate) fn moved(d: &Done) -> String {
    d.moved.iter().map(|m| format!("{} {} → {}", m.name, m.from, m.to)).collect::<Vec<_>>().join(", ")
}

/// Whether a round is due: something is kept, and a switch was turned since the last one began or it is half an hour old.
fn due(any: bool, turned: bool, since: Option<Duration>) -> bool {
    any && (turned || since.is_none_or(|t| t.as_secs() >= keep::EVERY))
}

impl super::Controller {
    pub(super) fn start_kept_projects(self: &Shared) {
        // A test starts no program and reads no project of the person's.
        if cfg!(test) {
            return;
        }
        let begun = Instant::now();
        let mut child: Option<(Child, u64)> = None;
        let mut last: Option<Instant> = None;
        let mut choices = orbiters_projects::discovery::fingerprint(&keep::choices_file());
        let mut any = keep::choices().any();
        self.schedule(Lane::Io, "kept-projects", |_| (), move |ctl| {
            if let Some((running, from)) = &mut child {
                match running.try_wait() {
                    Ok(None) => return Step::Wait(Some(RUNNING)),
                    Ok(Some(status)) if !status.success() => orbiters_core::log_warn!("kept projects: the round ended with {status}", status = status), // i18n: not shown (the log)
                    _ => {}
                }
                let done: Vec<Done> = keep::journal().projects.into_values().filter(|d| d.at >= *from).collect();
                child = None;
                ctl.kept_projects_say(&done);
            }
            let now = orbiters_projects::discovery::fingerprint(&keep::choices_file());
            let turned = std::mem::replace(&mut choices, now) != now;
            if turned {
                any = keep::choices().any();
            }
            if begun.elapsed() < FIRST && !turned {
                return Step::Wait(Some(FIRST.saturating_sub(begun.elapsed()).min(LOOK)));
            }
            if due(any, turned, last.map(|t| t.elapsed())) {
                last = Some(Instant::now());
                let from = orbiters_projects::discovery::now();
                match start(&keep::kept_now().into_iter().filter(|p| !ctl.may_update_packages(p)).collect::<Vec<_>>()) {
                    Ok(c) => {
                        child = Some((c, from));
                        return Step::Wait(Some(RUNNING));
                    }
                    Err(e) => orbiters_core::log_warn!("kept projects: the round could not start: {e:#}", e = e), // i18n: not shown (the log)
                }
            }
            Step::Wait(Some(LOOK))
        });
    }

    fn kept_projects_say(&self, done: &[Done]) {
        let window = self.subscribers.locked().iter().any(|m| m.shows_notices() && !m.closed());
        for (updated, text) in says(done) {
            let title = if updated { tr("Unity projects updated") } else { tr("Unity project not updated") };
            let shown = !window && crate::system_notice::here() && crate::system_notice::show(title, &text).map_err(|e| orbiters_core::log_warn!("kept projects: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
            if !shown {
                self.notify(if updated { super::NoticeKind::Success } else { super::NoticeKind::Warning }, text);
            }
        }
    }
}

fn start(not_ours: &[PathBuf]) -> anyhow::Result<Child> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--keep-projects").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW and BELOW_NORMAL_PRIORITY_CLASS: nobody waits for it.
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let mut child = crate::children::start(&mut cmd, "kept projects", crate::children::Tie::Job)?; // i18n: not shown (a process's role, in the log)
    // It waits for the list before anything else; one that cannot be told does nothing.
    let told = child.stdin.take().map(|mut input| std::io::Write::write_all(&mut input, &serde_json::to_vec(not_ours).unwrap_or_default()));
    if !matches!(told, Some(Ok(()))) {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("the round could not be told which projects are its own"); // i18n: not shown (the log)
    }
    Ok(child)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_projects::keep::Moved;

    fn done(name: &str, failed: Option<&str>) -> Done {
        let moved = vec![Moved { name: "Toolkit".into(), from: "0.5.1".into(), to: "0.5.2".into() }]; // i18n: not shown (test data)
        Done { name: name.into(), path: name.into(), at: 1, moved, failed: failed.map(Into::into), ..Default::default() }
    }

    #[test]
    fn a_round_says_what_it_did_and_what_it_could_not() {
        assert!(says(&[]).is_empty(), "nothing done, nothing said");
        let all: Vec<Done> = ["A", "B", "C", "D", "E"].iter().map(|n| done(n, None)).chain([done("F", Some("no room"))]).collect();
        let said = says(&all);
        assert_eq!(said.len(), 2);
        assert!(said[0].0 && said[0].1.contains("A: Toolkit 0.5.1 → 0.5.2") && said[0].1.contains("and 2 more projects"), "{said:?}");
        assert!(says(&[Done { again: true, ..done("F", Some("no room")) }]).is_empty(), "said the first time");
        assert!(!said[1].0 && said[1].1.contains('F') && said[1].1.contains("no room"), "{said:?}");
    }

    #[test]
    fn a_round_is_due_only_with_a_kept_project() {
        let half_hour = Some(Duration::from_secs(keep::EVERY));
        assert!(!due(false, true, None) && !due(false, false, half_hour));
        assert!(due(true, true, Some(Duration::ZERO)), "a switch turned acts at once");
        assert!(due(true, false, half_hour) && due(true, false, None));
        assert!(!due(true, false, Some(Duration::from_secs(60))));
    }
}
