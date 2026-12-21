//! Mac has no splash detector. Only follow an editor we started, and only its own log.
//! A stalled package manager never qualifies an editor for end_stuck.
use super::*;

impl Openings {
    pub(crate) fn started(&self, who: Identity) {
        held(&self.started).insert(who.pid, who);
    }

    pub(super) fn package_manager_stall(&self, system: &dyn System, e: &Editor, alone: bool) -> Option<PathBuf> {
        let who = held(&self.started).get(&e.pid)?.clone();
        let own = editor::own_log(&who.command);
        // Ordinary launches keep Unity's default Editor.log (also used for disk warnings).
        // Even when alone, a later editor could have replaced it and quit in the meantime.
        let log = match &own {
            Some(path) => path.clone(),
            None if alone => crate::editor_log()?,
            None => return None,
        };
        let modified = std::fs::metadata(&log).ok()?.modified().ok()?;
        if modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() < who.started || modified.elapsed().ok()? < STUCK_AFTER {
            return None;
        }
        let text = orbiters_core::vrchat_head::read_tail(&log, 64 * 1024);
        if !stalled(&text) {
            return None;
        }
        if own.is_none() && !text.lines().any(|line| line.trim().trim_matches('"') == e.project.to_string_lossy()) {
            return None;
        }
        (system.identity(e.pid)? == who).then_some(log)
    }
}

fn stalled(text: &str) -> bool {
    let Some((_, last)) = text.rsplit_once("Launching external process:") else { return false }; // i18n: not shown (Unity log)
    let mut lines = last.lines().filter(|l| !l.trim().is_empty());
    if !lines.next().is_some_and(|line| line.contains("/UnityPackageManager")) {
        return false;
    }
    // Silence, even at the launch line, is not a failure. Require the launcher's
    // own error and withdraw the warning if the manager subsequently connected.
    let mut failed = false;
    for line in lines {
        if line.contains("Connected to IPC") || line.contains("Resolving packages") || line.contains("Done resolving packages") { // i18n: not shown (Unity log)
            return false;
        }
        failed |= line.contains("task not launched"); // i18n: not shown (Unity log)
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::starting::fake::Fake;

    #[test]
    fn slow_start_is_not_a_package_manager_failure() {
        let launch = "Launching external process: …/UnityPackageManager";
        for tail in ["", "Waiting for connection", "trying to connect"] {
            assert!(!stalled(&format!("{launch}\n{tail}")), "{tail}");
        }
    }

    #[test]
    fn only_a_live_start_with_a_failed_package_manager_launch_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("attempt.log");
        let project = tmp.path().join("Avatar");
        let fake = Fake::with(11, &project, Face::Unknown);
        let o = Openings::default();
        held(&fake.identities).get_mut(&11).unwrap().command.extend(["-logFile".into(), log.display().to_string()]);
        let see = || o.see(&fake, &fake.editors(), &project, Instant::now());
        let silence = || std::fs::File::open(&log).unwrap().set_modified(std::time::SystemTime::now() - STUCK_AFTER - Duration::from_secs(2)).unwrap();
        let launch = "Launching external process: …/UnityPackageManager";
        let failure = format!("{launch}\n-[NSConcreteTask terminationStatus]: task not launched\n");
        std::fs::write(&log, &failure).unwrap();
        silence();
        assert_eq!(see(), Verdict::Open { pid: 11 }, "started elsewhere");
        o.started(fake.who(11));
        let warning = Verdict::PackageManager { log: log.clone() };
        assert_eq!(see(), warning);
        std::fs::write(&log, launch).unwrap();
        assert_eq!(see(), Verdict::Open { pid: 11 }, "too early");
        silence();
        assert_eq!(see(), Verdict::Open { pid: 11 });
        std::fs::write(&log, format!("{launch}\n[Package Manager] Waiting for connection")).unwrap();
        silence();
        assert_eq!(see(), Verdict::Open { pid: 11 });
        for progress in ["[Package Manager] Connected to IPC stream", "Done resolving packages in 28.25 seconds"] {
            std::fs::write(&log, format!("{failure}{progress}")).unwrap();
            silence();
            assert_eq!(see(), Verdict::Open { pid: 11 });
        }
        std::fs::write(&log, failure).unwrap();
        silence();
        held(&fake.identities).get_mut(&11).unwrap().started += 1;
        assert_eq!(see(), Verdict::Open { pid: 11 }, "pid reused");
        assert!(fake.ended().is_empty());
    }
}
