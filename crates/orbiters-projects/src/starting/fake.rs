//! A computer of a test's own for [`super::System`]: editors as the test sets them, and the processes it was asked to end. No
//! Unity is started, read or ended, and no real folder is touched.
use super::*;

#[derive(Default)]
pub(crate) struct Fake {
    pub editors: Mutex<Vec<Editor>>,
    pub looks: Mutex<HashMap<u32, Look>>,
    pub identities: Mutex<HashMap<u32, Identity>>,
    pub ended: Mutex<Vec<u32>>,
}

impl Fake {
    pub(crate) fn with(pid: u32, project: &Path, face: Face) -> Self {
        let fake = Fake::default();
        fake.put(pid, project, face);
        fake
    }
    /// An editor `pid` on `project`, silent (its counters still), its log its own.
    pub(crate) fn put(&self, pid: u32, project: &Path, face: Face) {
        held(&self.editors).push(Editor { pid, project: project.to_path_buf(), title: None, asking: false });
        held(&self.looks).insert(pid, Look { face: Some(face), cpu_ms: Some(1000), io: Some(0), log: Some(10), log_unreadable: false, log_path: Some(PathBuf::from("Editor.log")) });
        held(&self.identities).insert(pid, Identity { pid, started: 1_700_000_000 + u64::from(pid), command: vec!["Unity.exe".into(), "-projectPath".into(), project.display().to_string()] });
    }
    pub(crate) fn set(&self, pid: u32, f: impl FnOnce(&mut Look)) {
        f(held(&self.looks).get_mut(&pid).unwrap());
    }
    pub(crate) fn who(&self, pid: u32) -> Identity {
        held(&self.identities).get(&pid).cloned().unwrap()
    }
    pub(crate) fn ended(&self) -> Vec<u32> {
        held(&self.ended).clone()
    }
}

impl System for Fake {
    fn editors(&self) -> Vec<Editor> {
        held(&self.editors).clone()
    }
    fn locked(&self, _: &Path) -> bool {
        false
    }
    fn look(&self, pid: u32, _: &[Editor]) -> Look {
        held(&self.looks).get(&pid).cloned().unwrap_or_default()
    }
    fn identity(&self, pid: u32) -> Option<Identity> {
        held(&self.identities).get(&pid).cloned()
    }
    fn end_tree(&self, who: &Identity) -> anyhow::Result<()> {
        anyhow::ensure!(self.identity(who.pid).as_ref() == Some(who), "not that process");
        held(&self.ended).push(who.pid);
        held(&self.editors).retain(|e| e.pid != who.pid);
        Ok(())
    }
}
