//! Which of a project's packages have a newer version it can take, found with the same resolver the version lists
//! install with (`vpm::change`): every candidate is tried as the version list would install it, keeping only those
//! the other packages' declared dependency ranges and the project's Unity version allow, without changing the
//! VRChat SDK behind the person's back. Nothing is written: applying an update is `vpm::Change::Install` with the
//! versions found here.
use orbiters_i18n::tr;
use std::collections::HashMap;
use std::path::Path;
use vrc_get_vpm::unity_project::pending_project_changes::PackageChange;
use vrc_get_vpm::unity_project::AddPackageOperation;
use vrc_get_vpm::{PackageCollection, PackageInfo, UnityProject, VersionSelector};

/// Versions tried per package, newest first, before it is said to have none it can take.
const TRIES: usize = 8;
/// Versions of a package held back tried with the others changing too.
const TOGETHER: usize = 3;
/// How often Update all looks again in one project: an update may free the next.
const ROUNDS: usize = 6;

/// One package's change in a plan: from its installed version to another (`from` none: added as a dependency; `to`
/// none: removed).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Step {
    pub name: String,
    pub display_name: String,
    pub from: Option<String>,
    pub to: Option<String>,
    /// Why it changes, in a plan solving a conflict ([`coherent`]).
    pub why: Option<String>,
}
/// A newer version a package can take, and everything installing it changes (itself first).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Update {
    pub name: String,
    pub display_name: String,
    pub from: String,
    pub to: String,
    /// One of the VRChat SDK's packages: updated only from its own row, never by Update all.
    pub sdk: bool,
    pub steps: Vec<Step>,
}
impl Update {
    /// The other packages this update changes.
    pub fn also(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(|s| s.name != self.name)
    }
}
/// A newer version the project cannot take as it is, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Held {
    pub name: String,
    pub display_name: String,
    pub version: String,
    pub why: String,
}
/// Update all: the versions asked for at once and everything that changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Plan {
    pub targets: Vec<(String, String)>,
    pub steps: Vec<Step>,
    /// Updates not in it: the VRChat SDK's, and those that cannot go together with the others.
    pub left_out: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Updates {
    pub updates: Vec<Update>,
    pub held: Vec<Held>,
    pub all: Plan,
}
impl Updates {
    pub fn of(&self, name: &str) -> Option<&Update> {
        self.updates.iter().find(|u| u.name == name)
    }
}
/// The answer for releases only and with pre-releases (the panel's switch picks one; no new check when it turns).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Check {
    pub stable: Updates,
    pub prerelease: Updates,
    /// Why the project was not checked (its manifest is one upstream would rewrite on reading it).
    pub skipped: Option<String>,
}
impl Check {
    pub fn get(&self, prerelease: bool) -> &Updates {
        if prerelease {
            &self.prerelease
        } else {
            &self.stable
        }
    }
}

/// The VRChat SDK's packages (base, avatars, worlds, the resolver).
pub fn is_sdk(name: &str) -> bool {
    name.starts_with("com.vrchat.")
}

/// Checks the project at `path` against the repositories as they were last downloaded (`vpm::view` with `refresh`
/// downloads them again). Reads only.
pub async fn check(root: &Path, path: &Path) -> anyhow::Result<Check> {
    // An automatic check must not change the project: one VPM's loader would rewrite is left to an explicit change.
    std::fs::metadata(path.join("Packages/vpm-manifest.json"))?;
    if !crate::vpm::loads_unchanged(path)? {
        return Ok(Check { skipped: Some(tr("Its package list uses an old range spelling; change a package once to check for updates.").into()), ..Default::default() });
    }
    let (_, packages) = crate::vpm::collection(root, false).await?;
    let project = UnityProject::load(crate::disk::project_io(path)?).await?;
    Ok(Check { stable: find(&project, &packages, false).await, prerelease: find(&project, &packages, true).await, skipped: None })
}

/// What may be updated by itself in the project at `path` ([`crate::keep`]): releases of the major version it has, and in
/// [`Updates::all`] what of them goes together without moving the VRChat SDK, another package to a new major version, or taking
/// a package away. A newer major version is in [`Updates::held`]. Reads only.
pub async fn check_for_keeping(root: &Path, path: &Path) -> anyhow::Result<Updates> {
    std::fs::metadata(path.join("Packages/vpm-manifest.json"))?;
    if !crate::vpm::loads_unchanged(path)? {
        return Ok(Updates::default());
    }
    let (_, packages) = crate::vpm::collection(root, false).await?;
    let project = UnityProject::load(crate::disk::project_io(path)?).await?;
    // A package that is a git checkout is somebody's work: never replaced by itself.
    let own = |name: &str| path.join("Packages").join(name).join(".git").exists();
    Ok(search(&project, &packages, false, false, Some(&own)).await)
}

/// A step a person should decide: a new major version, or a package taken away.
fn major(step: &Step) -> bool {
    let first = |v: &str| v.split('.').next().map(str::to_string);
    match (&step.from, &step.to) {
        (Some(from), Some(to)) => first(from) != first(to),
        (Some(_), None) => true,
        _ => false,
    }
}

/// One read of the enabled listings shared by the cards. This path never downloads a
/// repository or opens a project for writing. The selected panel still builds the full plan.
pub struct Cached(crate::vpm::EnabledCollection);

impl Cached {
    pub async fn read(root: &Path) -> anyhow::Result<Self> {
        Ok(Self(crate::vpm::cached_collection(root).await?))
    }

    pub async fn project(&self, path: &Path) -> anyhow::Result<CardProject<'_>> {
        std::fs::metadata(path.join("Packages/vpm-manifest.json"))?;
        anyhow::ensure!(crate::vpm::loads_unchanged(path)?);
        let project = UnityProject::load(crate::disk::project_io(path)?).await?;
        Ok(CardProject { project, packages: &self.0 })
    }
}

pub struct CardProject<'a> {
    project: UnityProject,
    packages: &'a crate::vpm::EnabledCollection,
}

impl CardProject<'_> {
    pub async fn has_update(&self, prerelease: bool) -> bool {
        self.update_flags(prerelease).await.0
    }

    /// `(has_any_update, has_batch_plan_update)`: whether any locked package has a newer version, and whether at least
    /// one non-SDK package can be updated automatically by "Update all" without moving the VRChat SDK (alone, or with the
    /// others it goes with, as [`Updates::all`] has it).
    pub async fn update_flags(&self, prerelease: bool) -> (bool, bool) {
        let unity = self.project.unity_version();
        let names = HashMap::new();
        let mut locked: Vec<(String, vrc_get_vpm::version::Version)> = self.project.locked_packages().map(|l| (l.name().to_string(), l.version().clone())).collect();
        locked.sort_by(|a, b| a.0.cmp(&b.0));
        let mut any = false;
        let mut held = vec![];
        for (name, current) in &locked {
            let selector = VersionSelector::latest_for(Some(unity), prerelease);
            let mut candidates: Vec<PackageInfo<'_>> =
                self.packages.find_packages(name).filter(|p| p.version() > current && selector.satisfies(p.package_json())).collect();
            candidates.sort_by(|a, b| b.version().cmp(a.version()));
            candidates.dedup_by(|a, b| a.version() == b.version());
            if !is_sdk(name) && !candidates.is_empty() {
                held.push(name.clone());
            }
            for candidate in candidates.iter().take(TRIES) {
                if let Ok(steps) = attempt(&self.project, self.packages, &[*candidate], prerelease, &names).await {
                    if !is_sdk(name) && steps.iter().any(|s| is_sdk(&s.name)) {
                        continue;
                    }
                    any = true;
                    if !is_sdk(name) {
                        return (true, true);
                    }
                    break;
                }
            }
        }
        for name in &held {
            if together(&self.project, self.packages, &[], name, prerelease).await.is_some() {
                return (true, true);
            }
        }
        (any, false)
    }

    /// Check all unsatisfied requirements together against the same project and enabled
    /// feeds as the package panel. A newer Toolkit alone is not proof the project can take it.
    pub async fn fits(&self, requirements: &[(String, String)]) -> bool {
        let installed = |name: &str| self.project.get_locked(name).map(|p| p.version().to_string())
            .or_else(|| self.project.unlocked_packages().iter().filter_map(|(_, m)| m.as_ref())
                .find(|m| m.name() == name).map(|m| m.version().to_string()));
        let mut choices = Vec::new();
        for (name, range) in requirements {
            if installed(name).is_some_and(|v| crate::missing::accepts(range, &v)) {
                continue;
            }
            let selector = VersionSelector::latest_for(Some(self.project.unity_version()), false);
            let mut candidates: Vec<_> = self.packages.find_packages(name)
                .filter(|p| selector.satisfies(p.package_json()) && crate::missing::accepts(range, &p.version().to_string())).collect();
            if candidates.is_empty() {
                return false;
            }
            candidates.sort_by(|a, b| b.version().cmp(a.version()));
            candidates.dedup_by_key(|p| p.version().clone());
            choices.push(candidates);
        }
        if choices.is_empty() {
            return true;
        }
        let mut at = vec![0; choices.len()];
        for _ in 0..TRIES * TRIES {
            let requested: Vec<_> = choices.iter().zip(&at).map(|(list, &i)| list[i]).collect();
            if let Ok(steps) = attempt(&self.project, self.packages, &requested, false, &HashMap::new()).await {
                if requirements.iter().all(|(name, range)| {
                    let version = steps.iter().find(|s| s.name == *name).map_or_else(|| installed(name), |s| s.to.clone());
                    version.is_some_and(|v| crate::missing::accepts(range, &v))
                }) {
                    return true;
                }
            }
            if !at.iter_mut().zip(&choices).rev().any(|(i, list)| {
                *i = (*i + 1) % list.len();
                *i != 0
            }) {
                break;
            }
        }
        false
    }
}

/// Every installed package's newest version the project can take (releases only unless `prerelease`), what holds the
/// others back, and Update all's plan.
pub async fn find(project: &UnityProject, packages: &impl PackageCollection, prerelease: bool) -> Updates {
    search(project, packages, prerelease, false, None).await
}

/// `alone`: only what may be updated by itself, leaving out the packages it names.
async fn search(project: &UnityProject, packages: &impl PackageCollection, prerelease: bool, first_only: bool, alone: Option<&(dyn Fn(&str) -> bool + Sync)>) -> Updates {
    let unity = project.unity_version();
    let names = if first_only { HashMap::new() } else { display_names(project, packages) };
    let mut locked: Vec<(String, vrc_get_vpm::version::Version)> = project.locked_packages().map(|l| (l.name().to_string(), l.version().clone())).collect();
    locked.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Updates::default();
    for (name, current) in &locked {
        let selector = VersionSelector::latest_for(Some(unity), prerelease);
        let mut candidates: Vec<PackageInfo<'_>> =
            packages.find_packages(name).filter(|p| p.version() > current && selector.satisfies(p.package_json())).collect();
        candidates.sort_by(|a, b| b.version().cmp(a.version()));
        candidates.dedup_by(|a, b| a.version() == b.version());
        let Some(newest) = candidates.first().copied() else { continue };
        if alone.is_some() {
            candidates.retain(|c| c.version().major == current.major);
        }
        let mut first_why = None;
        let mut found = None;
        for candidate in candidates.iter().take(TRIES) {
            match attempt(project, packages, &[*candidate], prerelease, &names).await {
                Ok(steps) if alone.is_some_and(|own| steps.iter().any(|s| major(s) || own(&s.name))) => {
                    first_why.get_or_insert_with(|| tr("a major version, left to you").to_string());
                }
                Ok(steps) => {
                    // A package's update that would also move the VRChat SDK is not offered: the SDK changes from
                    // its own row only.
                    if !is_sdk(name) {
                        if let Some(sdk) = steps.iter().find(|s| is_sdk(&s.name)) {
                            first_why.get_or_insert_with(|| match sdk.to.as_deref() {
                                Some(version) => tr!("needs {package} {version}", package = sdk.display_name, version = version),
                                None => tr!("needs {package} removed", package = sdk.display_name),
                            });
                            continue;
                        }
                    }
                    found = Some((candidate.version().to_string(), steps));
                    break;
                }
                Err(why) => {
                    first_why.get_or_insert(why);
                }
            }
        }
        let display = names.get(name).cloned().unwrap_or_else(|| name.clone());
        match found {
            Some((to, steps)) => {
                if to != newest.version().to_string() {
                    out.held.push(Held {
                        name: name.clone(),
                        display_name: display.clone(),
                        version: newest.version().to_string(),
                        why: first_why.unwrap_or_default(),
                    });
                }
                out.updates.push(Update { name: name.clone(), display_name: display, from: current.to_string(), to, sdk: is_sdk(name), steps });
                if first_only {
                    return out;
                }
            }
            None => out.held.push(Held {
                name: name.clone(),
                display_name: display,
                version: newest.version().to_string(),
                why: first_why.unwrap_or_else(|| match alone {
                    Some(_) => tr("a major version, left to you").into(),
                    None => tr("cannot be installed with the other packages").into(),
                }),
            }),
        }
    }
    if !first_only {
        out.all = plan(project, packages, &out.updates, prerelease, &names, alone).await;
        if alone.is_none() {
            join(project, packages, &mut out, prerelease).await;
        }
    }
    out
}

/// Update all: every update but the SDK's, added one after the other while the whole still resolves without
/// conflicts and without moving the SDK.
async fn plan(project: &UnityProject, packages: &impl PackageCollection, updates: &[Update], prerelease: bool, names: &HashMap<String, String>, alone: Option<&(dyn Fn(&str) -> bool + Sync)>) -> Plan {
    let mut chosen: Vec<PackageInfo<'_>> = vec![];
    let mut out = Plan::default();
    for u in updates {
        if u.sdk {
            out.left_out.push(u.name.clone());
            continue;
        }
        let Ok(version) = u.to.parse() else { continue };
        let Some(info) = packages.find_package_by_name(&u.name, VersionSelector::specific_version(&version)) else {
            out.left_out.push(u.name.clone());
            continue;
        };
        let mut trial = chosen.clone();
        trial.push(info);
        match attempt(project, packages, &trial, prerelease, names).await {
            Ok(steps) if !steps.iter().any(|s| is_sdk(&s.name) || alone.is_some_and(|own| major(s) || own(&s.name))) => {
                chosen = trial;
                out.steps = steps;
            }
            _ => out.left_out.push(u.name.clone()),
        }
    }
    out.targets = chosen.iter().map(|p| (p.name().to_string(), p.version().to_string())).collect();
    // The packages asked for first, in the list's order, then what they bring along.
    out.steps.sort_by_key(|s| (out.targets.iter().position(|(n, _)| *n == s.name).unwrap_or(usize::MAX), s.name.clone()));
    out
}

/// Adds to Update all the packages that only go in together: tools that each take only the Toolkit they came with hold one
/// another back, and one at a time none of them has an update (batch 1236).
async fn join(project: &UnityProject, packages: &impl PackageCollection, out: &mut Updates, prerelease: bool) {
    for held in &out.held {
        if is_sdk(&held.name) || out.all.steps.iter().any(|s| s.name == held.name && s.to.as_deref() == Some(held.version.as_str())) {
            continue;
        }
        // What is in the plan stays in it, at the version it has there.
        let Some(joined) = together(project, packages, &out.all.targets, &held.name, prerelease).await else { continue };
        let kept = out.all.steps.iter().all(|s| joined.steps.iter().any(|j| j.name == s.name && !older(&j.to, &s.to)));
        if kept && joined.steps.len() > out.all.steps.len() {
            out.all.targets = joined.install;
            out.all.steps = joined.steps.into_iter().map(|s| Step { why: None, ..s }).collect();
        }
    }
    let all = &mut out.all;
    let targets = all.targets.clone();
    all.left_out.retain(|n| !targets.iter().any(|(t, _)| t == n));
    all.steps.sort_by_key(|s| (targets.iter().position(|(n, _)| *n == s.name).unwrap_or(usize::MAX), s.name.clone()));
    let reached = |name: &str, version: &str| all.steps.iter().any(|s| s.name == name && s.to.as_deref() == Some(version));
    out.held.retain(|h| !reached(&h.name, &h.version));
}

fn older(a: &Option<String>, b: &Option<String>) -> bool {
    let version = |v: &Option<String>| v.as_deref().and_then(|v| v.parse::<vrc_get_vpm::version::Version>().ok());
    version(a) < version(b)
}

/// The newest versions of `name` tried with others changing too ([`crate::coherent`]), beside `chosen`: only what moves
/// nothing back, takes nothing away and leaves the VRChat SDK where it is.
async fn together(project: &UnityProject, packages: &impl PackageCollection, chosen: &[(String, String)], name: &str, prerelease: bool) -> Option<crate::coherent::Plan> {
    let current = project.get_locked(name)?.version().clone();
    let selector = VersionSelector::latest_for(Some(project.unity_version()), prerelease);
    let mut versions: Vec<_> = packages.find_packages(name).filter(|p| p.version() > &current && selector.satisfies(p.package_json())).map(|p| p.version().clone()).collect();
    versions.sort_by(|a, b| b.cmp(a));
    versions.dedup();
    for version in versions.iter().take(TOGETHER) {
        let mut asked: Vec<(String, String)> = chosen.iter().filter(|(n, _)| n != name).cloned().collect();
        asked.push((name.to_string(), version.to_string()));
        let plan = crate::coherent::solve_with(project, packages, &asked, &[], prerelease).await;
        if plan.solved() && !plan.steps.iter().any(|s| is_sdk(&s.name) || s.to.is_none() || (s.from.is_some() && older(&s.to, &s.from))) {
            return Some(plan);
        }
    }
    None
}

/// What installing `requested` changes, as the version list installs it (`vpm::change`), or why it cannot.
async fn attempt<'env>(
    project: &UnityProject,
    packages: &'env impl PackageCollection,
    requested: &[PackageInfo<'env>],
    prerelease: bool,
    names: &HashMap<String, String>,
) -> Result<Vec<Step>, String> {
    let changes = project.add_package_request(packages, requested, AddPackageOperation::AutoDetected, prerelease).await.map_err(|e| e.to_string())?;
    if !changes.conflicts().is_empty() {
        let mut with: Vec<String> = vec![];
        let mut unity = false;
        for info in changes.conflicts().values() {
            unity |= info.conflicts_with_unity();
            for n in info.conflicting_packages() {
                let n = names.get(n.as_ref()).cloned().unwrap_or_else(|| n.to_string());
                if !with.contains(&n) {
                    with.push(n);
                }
            }
        }
        with.sort();
        return Err(match (with.is_empty(), unity) {
            (true, _) => tr!("needs another Unity version than {unity}", unity = project.unity_version()),
            (false, _) => tr!("conflicts with {packages}", packages = with.join(", ")),
        });
    }
    let display = |n: &str| names.get(n).cloned().unwrap_or_else(|| n.to_string());
    let mut steps: Vec<Step> = changes
        .package_changes()
        .iter()
        .filter_map(|(name, change)| {
            let from = project.get_locked(name).map(|l| l.version().to_string());
            let to = match change {
                PackageChange::Install(i) => Some(i.install_package()?.version().to_string()),
                PackageChange::Remove(_) => None,
            };
            (from != to).then(|| Step { name: name.to_string(), display_name: display(name), from, to, why: None })
        })
        .collect();
    let first: Vec<&str> = requested.iter().map(|p| p.name()).collect();
    steps.sort_by_key(|s| (first.iter().position(|n| *n == s.name).unwrap_or(usize::MAX), s.name.clone()));
    Ok(steps)
}

/// Packages' names as people read them: the installed package's, else the repositories' newest.
pub(crate) fn display_names(project: &UnityProject, packages: &impl PackageCollection) -> HashMap<String, String> {
    let mut out: HashMap<String, (vrc_get_vpm::version::Version, String)> = HashMap::new();
    for p in packages.get_all_packages() {
        if let Some(d) = p.display_name() {
            let e = out.entry(p.name().to_string()).or_insert_with(|| (p.version().clone(), d.to_string()));
            if p.version() > &e.0 {
                *e = (p.version().clone(), d.to_string());
            }
        }
    }
    let mut out: HashMap<String, String> = out.into_iter().map(|(k, (_, d))| (k, d)).collect();
    for (name, manifest) in project.installed_packages() {
        if let Some(d) = manifest.display_name() {
            out.insert(name.to_string(), d.to_string());
        }
    }
    // A folder of the project's Packages that no repository installed (a package in development, a copy put there by
    // hand) is named by its own package.json.
    for manifest in project.unlocked_packages().iter().filter_map(|(_, m)| m.as_ref()) {
        if let Some(d) = manifest.display_name() {
            out.insert(manifest.name().to_string(), d.to_string());
        }
    }
    out
}

/// Progress update emitted as [`apply_all`] steps sequentially through projects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchProgress {
    /// 1-based index of the project currently being updated.
    pub index: usize,
    pub total: usize,
    pub path: std::path::PathBuf,
    pub name: String,
}

/// A project [`apply_all`] did not finish: which, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failed {
    pub path: std::path::PathBuf,
    pub name: String,
    pub why: String,
}

/// What stays behind in a project though it has a newer version: another package holds it, or it needs a newer VRChat SDK.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    pub path: std::path::PathBuf,
    pub held: Vec<Held>,
}

/// Summary returned when [`apply_all`] finishes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchSummary {
    /// Projects something was updated in.
    pub updated: usize,
    pub skipped: usize,
    pub failed: Vec<Failed>,
    pub left: Vec<Left>,
}

/// What [`update_all`] did in one project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub changed: bool,
    pub held: Vec<Held>,
    /// Why it stopped before everything was updated.
    pub stopped: Option<String>,
}

/// Update all in the project at `path`: its plan made now, on the packages as they are, applied, and looked at again until
/// nothing is left that goes in. One press is the whole of it: an update may free another, and a plan another change
/// overtook is made again rather than applied or given up.
pub async fn update_all(root: &Path, path: &Path, prerelease: bool) -> Applied {
    let mut out = Applied::default();
    // What was refused last: the plan, and the packages it was made on.
    let mut tried = None;
    let mut failed: Option<String> = None;
    for _ in 0..ROUNDS {
        let made_on = crate::vpm::Approved::list(path);
        let checked = match check(root, path).await {
            Ok(c) => c,
            Err(e) => {
                out.stopped = Some(format!("{e:#}"));
                return out;
            }
        };
        if let Some(why) = checked.skipped {
            out.stopped = Some(why);
            return out;
        }
        let Updates { held, all, .. } = checked.get(prerelease).clone();
        out.held = held.into_iter().filter(|h| !is_sdk(&h.name)).collect();
        if all.targets.is_empty() {
            return out;
        }
        // The same plan refused twice on the same packages is refused for good. Overtaken by another change, it is made again on
        // what that change left, and may well name the same versions.
        let plan = (all.targets.clone(), made_on);
        if failed.is_some() && tried.as_ref() == Some(&plan) {
            break;
        }
        let names = all.targets.iter().map(|(n, v)| (n.clone(), Some(v.clone()))).collect();
        match crate::vpm::change(root, path, crate::vpm::Change::Install { names, prerelease }).await {
            Ok(()) => {
                out.changed = true;
                failed = None;
            }
            Err(e) => failed = Some(format!("{e:#}")),
        }
        tried = Some(plan);
    }
    out.stopped = failed;
    out
}

/// Sequentially updates every project in `projects` (`(path, name)`) through [`update_all`],
/// respecting each project's locks, authority rules, and rollback journal. A failure in one project is recorded and
/// never aborts or corrupts the remaining projects.
pub async fn apply_all(
    root: &Path,
    projects: &[(std::path::PathBuf, String)],
    prerelease: bool,
    mut on_progress: impl FnMut(BatchProgress),
) -> BatchSummary {
    let total = projects.len();
    let mut summary = BatchSummary::default();
    for (i, (path, name)) in projects.iter().enumerate() {
        on_progress(BatchProgress { index: i + 1, total, path: path.clone(), name: name.clone() });
        let done = update_all(root, path, prerelease).await;
        if done.changed {
            summary.updated += 1;
        }
        match done.stopped {
            Some(why) => summary.failed.push(Failed { path: path.clone(), name: name.clone(), why }),
            None if !done.changed => summary.skipped += 1,
            None => {}
        }
        if !done.held.is_empty() {
            summary.left.push(Left { path: path.clone(), held: done.held });
        }
    }
    summary
}
