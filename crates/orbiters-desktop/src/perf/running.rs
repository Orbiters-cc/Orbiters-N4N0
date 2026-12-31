//! The programs that run on this computer. On Windows they are Windows' own list, and none of them is opened for it: beside a game with an
//! anti-cheat a program that opens every process is one that looks like a cheat (`orbiters_core::win_process`). Where a program is, only
//! those are asked whose name says that they are the ones meant.
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub pid: u32,
    /// Its file name.
    pub name: String,
    /// When it started, in Unix seconds.
    pub started: u64,
}

impl Program {
    pub fn is_one_of(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.name.eq_ignore_ascii_case(n))
    }
}

/// The programs running now, for anyone on this computer.
#[cfg(windows)]
pub fn programs() -> Vec<Program> {
    let of = |p: orbiters_core::win_process::Process| Program { pid: p.pid, started: p.started_s(), name: p.name };
    orbiters_core::win_process::all().into_iter().map(of).collect()
}

/// Those with one of these file names, and where each one is: it alone is asked. One that does not say is left out.
#[cfg(windows)]
pub fn programs_at(names: &[&str]) -> Vec<(Program, PathBuf)> {
    programs().into_iter().filter(|p| p.is_one_of(names)).filter_map(|p| Some((orbiters_core::win_process::file_of(p.pid)?, p))).map(|(file, p)| (p, file)).collect()
}

#[cfg(not(windows))]
fn listed(more: sysinfo::ProcessRefreshKind) -> sysinfo::System {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, more.without_tasks()); // not on Windows
    system
}

#[cfg(not(windows))]
fn program(p: &sysinfo::Process) -> Program {
    Program { pid: p.pid().as_u32(), name: p.name().to_string_lossy().into_owned(), started: p.start_time() }
}

#[cfg(not(windows))]
pub fn programs() -> Vec<Program> {
    listed(sysinfo::ProcessRefreshKind::nothing()).processes().values().map(program).collect()
}

#[cfg(not(windows))]
pub fn programs_at(names: &[&str]) -> Vec<(Program, PathBuf)> {
    let all = listed(sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always));
    all.processes().values().filter_map(|p| Some((program(p), p.exe()?.to_path_buf()))).filter(|(p, _)| p.is_one_of(names)).collect()
}

/// Whether a program with one of these file names runs.
pub fn runs(names: &[&str]) -> bool {
    programs().iter().any(|p| p.is_one_of(names))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test is among them, by its name, its number and its start; asked where it is, it says so.
    #[test]
    fn this_one_is_among_them() {
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_string_lossy().into_owned();
        let of_me = |p: &Program| p.pid == std::process::id();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let found = programs().into_iter().find(of_me).expect("this test");
        assert!(found.started <= now + 1 && found.started + 24 * 3600 > now, "{} {now}", found.started);
        // (A Mac keeps part of a long name.)
        if cfg!(windows) {
            assert!(found.is_one_of(&["other.exe", &name.to_uppercase()]) && runs(&[&name]));
            let (at, file) = programs_at(&[&name]).into_iter().find(|(p, _)| of_me(p)).expect("where it is");
            assert_eq!((at, file.canonicalize().unwrap()), (found, me.canonicalize().unwrap()));
        }
        assert!(!runs(&["no program is called this.exe"]) && programs_at(&["no program is called this.exe"]).is_empty());
    }
}
