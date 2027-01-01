//! Projects whose packages are kept up to date by themselves (batch 1235, "Keep up to date"): which ones the person asked for
//! (`Orbiters/kept-projects.json`: a choice for every project, and the projects set apart from it), what one round does
//! ([`round`]), and what each project's last round did (`Orbiters/kept-projects-done.json`), which the page and the service's
//! notification say.
//!
//! A round installs what Update all would install ([`updates::check_for_keeping`]), less what a person should decide: a major
//! version, the VRChat SDK, a pre-release, a change that takes a package away, a package that is a git checkout of its own. It
//! goes through [`vpm::change_while_closed`] with [`vpm::Change::Plan`]: every folder it changes is kept until the whole plan went
//! through, and put back when it does not. A project open in Unity is left for a later round.
use crate::keep_why::Why;
pub use crate::starting::Stop;
use crate::{discovery, own, updates, vpm};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The same updates that failed are tried again after this, not at every round.
pub const TRY_AGAIN: u64 = 24 * 3600;
/// And at the next round ([`EVERY`]) when what stopped them may be over by then ([`Why::passes`]).
const TRY_SOON: u64 = EVERY / 2;
/// Package repositories are asked again at most this often, as the page does.
pub const EVERY: u64 = 30 * 60;

/// Which projects are kept up to date.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    /// Every project, those found later too.
    #[serde(default)]
    pub all: bool,
    /// Projects set by hand, by [`discovery::key`], whatever `all` says.
    #[serde(default)]
    projects: BTreeMap<String, bool>,
}

impl Choices {
    /// Whether the project in `path` is kept. `shown` is false for one hidden from the page: only its own switch keeps it.
    pub fn keeps(&self, path: &Path, shown: bool) -> bool {
        self.projects.get(&discovery::key(path)).copied().unwrap_or(self.all && shown)
    }
    /// Whether any project may be.
    pub fn any(&self) -> bool {
        self.all || self.projects.values().any(|on| *on)
    }
    pub fn set(&mut self, path: &Path, on: bool) {
        self.projects.insert(discovery::key(path), on);
    }
    /// Every project on or off: those set by hand follow.
    pub fn set_all(&mut self, on: bool) {
        self.all = on;
        self.projects.clear();
    }
}

/// A package a round moved from a version to another.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// What the last round that had something to do in a project did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub path: PathBuf,
    pub name: String,
    /// Seconds since 1970.
    pub at: u64,
    /// What it installed, or, with `failed`, what it tried to.
    pub moved: Vec<Moved>,
    /// How the project was left when they could not be installed. [`Done::why`] is the whole of it.
    #[serde(default)]
    pub failed: Option<String>,
    /// What stopped it, when it is one of those known.
    #[serde(default)]
    pub reason: Option<Why>,
    /// The same updates failed for the same reason the time before: said already.
    #[serde(default)]
    pub again: bool,
}

impl Done {
    fn fail(&mut self, e: &anyhow::Error) {
        self.reason = Why::of(e);
        // With a known reason the error's own words are left out, but not what this app says of how the project was left.
        let ours = e.is::<&'static str>() || e.is::<String>();
        self.failed = Some(match &self.reason {
            Some(_) if ours => e.to_string(),
            Some(_) => tr("Nothing was changed: the project's packages are as they were").to_string(),
            None => format!("{e:#}").split_whitespace().collect::<Vec<_>>().join(" "),
        });
    }

    fn try_again(&self) -> u64 {
        if self.reason.as_ref().is_some_and(Why::passes) {
            TRY_SOON
        } else {
            TRY_AGAIN
        }
    }

    /// Why its updates were not installed: what stopped them, how the project was left, and when they are tried again.
    pub fn why(&self) -> Option<String> {
        let left = self.failed.as_deref()?.trim_end_matches('.');
        let next = if self.try_again() == TRY_SOON {
            tr("It tries again within the hour.")
        } else {
            tr("It tries again tomorrow, or as soon as another update is out.")
        };
        let stopped = self.reason.as_ref().map(|r| r.words() + " ").unwrap_or_default();
        Some(format!("{stopped}{left}. {next}"))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    /// When repositories were last asked by a round, in seconds since 1970.
    #[serde(default)]
    pub asked: u64,
    /// The last round of each project, by [`discovery::key`].
    #[serde(default)]
    pub projects: BTreeMap<String, Done>,
}

impl Journal {
    pub fn of(&self, path: &Path) -> Option<&Done> {
        self.projects.get(&discovery::key(path))
    }
}

pub fn choices_file() -> PathBuf {
    crate::data_dir().join("kept-projects.json")
}
pub fn journal_file() -> PathBuf {
    crate::data_dir().join("kept-projects-done.json")
}

pub fn choices() -> Choices {
    choices_from(&choices_file())
}
pub fn choices_from(file: &Path) -> Choices {
    own::read(file).unwrap_or_default()
}
pub fn journal() -> Journal {
    journal_from(&journal_file())
}
pub fn journal_from(file: &Path) -> Journal {
    own::read(file).unwrap_or_default()
}

/// One switch turned, saved as that change alone (the window and the service each have the list). Call on a worker.
pub fn change(edit: impl FnOnce(&mut Choices)) -> anyhow::Result<()> {
    change_in(&choices_file(), edit)
}
pub fn change_in(file: &Path, edit: impl FnOnce(&mut Choices)) -> anyhow::Result<()> {
    own::change(file, Choices::default, |c: &mut Choices| edit(c))
}

/// The projects a round looks at: in the person's list, there, and kept.
pub fn kept(choices: &Choices, projects: &[discovery::Project], hidden: &std::collections::BTreeSet<String>) -> Vec<(PathBuf, String)> {
    projects
        .iter()
        .filter(|p| p.registered && !p.missing && choices.keeps(&p.path, !crate::hidden::contains(hidden, &p.path)))
        .map(|p| (p.path.clone(), p.name.clone()))
        .collect()
}

/// One round over `projects` with the repositories as they were last downloaded: each one closed in Unity gets the updates that may
/// be made by themselves. `journal` is written after each project, so that a round stopped halfway is known up to there. A failure
/// in one project never stops the others. Returns what this round did. Once `stop` is asked it goes no further: a project whose
/// updates were only being downloaded is as it was, and a later round makes them.
pub async fn round(root: &Path, projects: &[(PathBuf, String)], journal: &Path, open: &(dyn Fn(&Path) -> bool + Sync), stop: &Stop) -> Vec<Done> {
    let mut out = vec![];
    for (path, name) in projects {
        if stop.asked() {
            break;
        }
        // Open in Unity, or waiting for Creator Companion's migration: for a later round.
        if open(path) || vpm::may_change(path).is_err() {
            continue;
        }
        // What an earlier round left beside it as the app quit goes now, whether there is an update or not.
        vpm::settle_stopped(root, path);
        let Ok(checked) = updates::check_for_keeping(root, path).await else { continue };
        let plan = checked.all;
        if plan.targets.is_empty() {
            continue;
        }
        let moved: Vec<Moved> = plan
            .steps
            .iter()
            .filter_map(|s| Some(Moved { name: s.display_name.clone(), from: s.from.clone()?, to: s.to.clone()? }))
            .collect();
        let before = journal_from(journal);
        let now = discovery::now();
        let same = before.of(path).filter(|d| d.failed.is_some() && d.moved == moved);
        if same.is_some_and(|d| now.saturating_sub(d.at) < d.try_again()) {
            continue;
        }
        let change = vpm::Change::Plan { install: plan.targets, remove: vec![], prerelease: false };
        let mut done = Done { path: path.clone(), name: name.clone(), at: now, moved, ..Default::default() };
        match vpm::change_while_closed(root, path, change, open, stop).await {
            Ok(()) => {}
            // Unity was opened on it meanwhile: nothing was changed, and a later round does it.
            Err(e) if e.is::<vpm::OpenInUnity>() => continue,
            Err(_) if stop.asked() => break,
            Err(e) => {
                orbiters_core::log_warn!("kept projects: one was not updated: {e:#}", e = e); // i18n: not shown (the log)
                done.fail(&e);
                done.again = same.is_some_and(|d| d.reason == done.reason);
            }
        }
        if let Err(e) = own::change(journal, Journal::default, |j: &mut Journal| {
            j.projects.insert(discovery::key(path), done.clone());
        }) {
            orbiters_core::log_warn!("kept projects: what was done could not be noted: {e:#}", e = e); // i18n: not shown (the log)
        }
        out.push(done);
    }
    out
}

/// The folders of the projects kept on this computer now.
pub fn kept_now() -> Vec<PathBuf> {
    kept(&choices(), &discovery::cached().projects, &crate::hidden::load()).into_iter().map(|p| p.0).collect()
}

fn leave_out(projects: &mut Vec<(PathBuf, String)>, not_ours: &[PathBuf]) {
    let keys: std::collections::BTreeSet<String> = not_ours.iter().map(|p| discovery::key(p)).collect();
    projects.retain(|p| !keys.contains(&discovery::key(&p.0)));
}

/// A whole round on this computer: the repositories asked when it was [`EVERY`] ago, then every kept project. Call on a process of its
/// own (`--keep-projects`): the repositories' listings take memory that a process ending gives back whole.
///
/// `not_ours`: kept the same on several computers, and another one updates their packages (their updates come from there).
pub fn run(not_ours: &[PathBuf], stop: &Stop) -> anyhow::Result<Vec<Done>> {
    let choices = choices();
    let mut projects = kept(&choices, &discovery::cached().projects, &crate::hidden::load());
    leave_out(&mut projects, not_ours);
    if projects.is_empty() {
        return Ok(vec![]);
    }
    let root = crate::vcc_dir();
    let file = journal_file();
    crate::runtime()?.block_on(async {
        let now = discovery::now();
        if now.saturating_sub(journal_from(&file).asked) >= EVERY {
            // Without a connection the listings downloaded last answer: what they offer may still be downloaded, or fail and be said.
            if let Err(e) = vpm::collection(&root, true).await {
                orbiters_core::log_warn!("kept projects: the repositories could not be asked: {e:#}", e = e); // i18n: not shown (the log)
            }
            own::change(&file, Journal::default, |j: &mut Journal| j.asked = now)?;
        }
        Ok(round(&root, &projects, &file, &crate::unity_open, stop).await)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project kept the same on several computers is updated by one of them: two at once would be two changes of it.
    #[test]
    fn what_another_computer_keeps_is_left_out_of_the_round() {
        let of = |p: &str| (PathBuf::from(p), p.to_string());
        let mut projects = vec![of("/Unity/A"), of("/Unity/B")];
        leave_out(&mut projects, &[PathBuf::from("/Unity/B")]);
        assert_eq!(projects, [of("/Unity/A")]);
        leave_out(&mut projects, &[]);
        assert_eq!(projects.len(), 1);
    }

    #[test]
    fn one_switch_for_all_and_one_per_project() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("kept.json");
        let (a, b) = (Path::new("H:/Unity/A"), Path::new("H:/Unity/B"));
        assert!(!choices_from(&file).any(), "off until asked for");
        change_in(&file, |c| c.set(a, true)).unwrap();
        let c = choices_from(&file);
        assert!(c.any() && c.keeps(a, true) && !c.keeps(b, true));
        // Every project: those set by hand follow, then one is left out.
        change_in(&file, |c| c.set_all(true)).unwrap();
        change_in(&file, |c| c.set(b, false)).unwrap();
        let c = choices_from(&file);
        assert!(c.keeps(a, true) && !c.keeps(b, true));
        assert!(!c.keeps(a, false), "one hidden from the page is not among all");
        change_in(&file, |c| c.set(a, true)).unwrap();
        assert!(choices_from(&file).keeps(a, false), "but its own switch keeps it");
        change_in(&file, |c| c.set_all(false)).unwrap();
        assert!(!choices_from(&file).any());
    }

    #[test]
    fn a_failure_says_why_how_it_was_left_and_when_it_is_tried_again() {
        let left = "Nothing was changed: the project's packages are as they were";
        let said = |e: anyhow::Error| {
            let mut done = Done::default();
            done.fail(&e);
            done.why().unwrap()
        };
        let offline = std::io::Error::other("error sending request for url (https://github.com/a.zip): client error (Connect): dns error: x (os error 11001)");
        let soon = "It tries again within the hour.";
        assert_eq!(said(anyhow::Error::from(offline).context(left)), format!("There was no internet connection, or github.com could not be found. {left}. {soon}"));
        // Its own words when the reason is not a known one, on one line.
        let tomorrow = "It tries again tomorrow, or as soon as another update is out.";
        assert_eq!(said(anyhow::anyhow!("odd\nthing").context(left)), format!("{left}: odd thing. {tomorrow}"));
        // Never "nothing was changed" when this app says otherwise.
        let kept = "Not everything could be put back: x.".to_string();
        let full = std::io::Error::other("write (os error 112)");
        #[cfg(windows)]
        assert_eq!(said(anyhow::Error::from(full).context(kept)), format!("There is not enough free space on the disk. Not everything could be put back: x. {tomorrow}"));
        #[cfg(not(windows))]
        let _ = (kept, full);
        // A list written before the reasons.
        let old: Done = serde_json::from_str(r#"{"path":"A","name":"A","at":1,"moved":[],"failed":"x"}"#).unwrap();
        assert_eq!(old.why().unwrap(), format!("x. {tomorrow}"));
    }

    #[test]
    fn only_listed_projects_that_are_there_are_kept() {
        let project = |path: &str, registered, missing| discovery::Project { path: path.into(), name: path.into(), registered, missing, ..Default::default() };
        let all = [project("A", true, false), project("Found", false, false), project("Gone", true, true), project("Hidden", true, false)];
        let hidden = [discovery::key(Path::new("Hidden"))].into();
        let choices = Choices { all: true, ..Default::default() };
        assert_eq!(kept(&choices, &all, &hidden), vec![(PathBuf::from("A"), "A".to_string())]);
    }
}
