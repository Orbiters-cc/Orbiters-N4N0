//! Screenshots of the packages' updates, the missing packages' card, the conflict dialog and a project open in Unity
//! (`screenshot/projects_panel.rs`): stand-ins; no check, lookup, editor or request runs.
use orbiters_i18n::tr;
use super::state::{Modal, State};
use orbiters_projects::updates::{Check, Held, Plan, Step, Update, Updates};
use orbiters_projects::{coherent, editor::Session, missing, vpm};

// The names and versions of the screenshot scene's conflict, the packages and SDK it is about.
const SDK: &str = "VRChat SDK - Avatars"; // i18n: not shown (a sample package name)
const NEW_SDK: &str = "3.9.0"; // i18n: not shown (a sample version)
const HOLDERS: &str = "Gesture Manager, Av3Manager"; // i18n: not shown (sample package names)

/// What the plan of a conflict says of a package that has to move with the SDK (`coherent::solve`'s own words).
fn accepts(current: &str, range: &str, v: &str) -> String {
    tr!("{current} accepts {package} {range} only; {v} works with {wanted}", current = current, package = SDK, range = range, v = v, wanted = NEW_SDK)
}

fn step(n: &str, d: &str, from: Option<&str>, to: Option<&str>, why: Option<&str>) -> Step {
    Step { name: n.into(), display_name: d.into(), from: from.map(Into::into), to: to.map(Into::into), why: why.map(Into::into) }
}

impl State {
    /// Batch 1236: what waits for what, what was not done, and N4N0's way through Unity.
    fn stage_waiting(&mut self, name: &str) {
        use super::dialogs::LOST_AFTER;
        use super::state::{Flow, MIXER};
        use super::waiting::{Undone, Work};
        use orbiters_core::account::Server;
        use std::time::Instant;
        let Some(first) = self.scan.projects.first().cloned() else { return };
        let this = vec![(first.path.clone(), first.name.clone())];
        match name {
            "projects-mixer-waits" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_mixer = true;
                self.fixture_action = Some(orbiters_i18n::tr!("Updating {n} packages…", n = 3));
                self.line.wait_for_screenshots(Work::Mixer(first));
            }
            "projects-updates-wait" | "projects-update-all-waits" => {
                if name == "projects-updates-wait" {
                    self.busy_package = Some(MIXER.into());
                } else {
                    self.selected = None;
                    self.scroll_to_packages = false;
                }
                self.fixture_action = Some(tr("Adding Mixer…").into());
                self.line.wait_for_screenshots(Work::Updates(this));
            }
            "projects-updates-undone" => {
                self.scroll_to_packages = false;
                let other = "Av3Manager";
                self.say_undone(Undone {
                    path: first.path.clone(),
                    title: tr("Mixer was not added").into(),
                    why: tr("Nothing was changed: the project's packages are as they were").into(),
                    act: tr("Try again").into(),
                    work: Work::Mixer(first.clone()),
                    held: false,
                });
                self.updates_ended(&orbiters_projects::updates::BatchSummary {
                    updated: 1,
                    left: vec![orbiters_projects::updates::Left {
                        path: first.path.clone(),
                        held: vec![Held { name: "test.tool".into(), display_name: "Gesture Manager".into(), version: "3.9.4".into(), why: orbiters_i18n::tr!("conflicts with {packages}", packages = other) }], // i18n: not shown (sample package names)
                    }],
                    ..Default::default()
                });
            }
            "projects-n4n0-continue" | "projects-setup-other-server" | "projects-setup-other-server-again" | "projects-setup-other-server-open" | "projects-setup-other-project" | "projects-setup-close-yourself" | "projects-setup-switch-there" | "projects-setup-refused-there" | "projects-setup-long-wait" | "projects-setup-asks" | "projects-setup-said-done" | "projects-setup-stopped" => {
                let why = tr("Nothing was changed: the project's packages are as they were").to_string();
                let mut flow = Flow::stopped(first.clone(), first.avatars[0].clone(), None, why);
                flow.acknowledged = true;
                if name != "projects-setup-stopped" {
                    flow.result = None;
                    flow.unity_open = true;
                }
                match name {
                    "projects-setup-other-server" => flow.unity.other = Some(Server::Development),
                    "projects-setup-other-server-again" => {
                        flow.unity.other = Some(Server::Development);
                        flow.unity.switched = true;
                    }
                    "projects-setup-other-server-open" => {
                        flow.unity.other = Some(Server::Development);
                        self.sessions.insert(first.path.clone(), (orbiters_projects::editor::Session::Open { pid: 4242 }, None));
                    }
                    "projects-setup-switch-there" => {
                        flow.request = Some("00000000-0000-4000-8000-000000000001".into());
                        flow.unity.itself = true;
                        self.sessions.insert(first.path.clone(), (orbiters_projects::editor::Session::Open { pid: 4242 }, None));
                    }
                    "projects-setup-refused-there" => {
                        flow.sent = orbiters_projects::setup::request(first.avatars[0].clone(), 29, Server::Production.api(), "0").ok();
                        flow.result = Some(orbiters_projects::setup::ResultFile {
                            schema: 1,
                            id: String::new(),
                            status: orbiters_projects::setup::Status::Failed,
                            message: String::new(),
                            finished_utc: String::new(),
                            installed: vec![],
                            reason: Some(orbiters_projects::setup::OTHER_SERVER.into()),
                            unity_server: Some(Server::Development.api().into()),
                            avatars: vec![],
                        });
                        self.sessions.insert(first.path.clone(), (orbiters_projects::editor::Session::Open { pid: 4242 }, None));
                    }
                    "projects-setup-close-yourself" => {
                        flow.unity.other = Some(Server::Development);
                        flow.unity.switched = true;
                        flow.unity.reopening = true;
                        flow.unity.by_hand = true;
                        flow.unity.leaving = Some(4242);
                        self.sessions.insert(first.path.clone(), (orbiters_projects::editor::Session::Open { pid: 4242 }, None));
                    }
                    "projects-setup-other-project" => {
                        flow.unity.closed_first = true;
                        flow.unity.other = Some(Server::Development);
                        flow.unity.reopening = true;
                        if let Some(p) = self.scan.projects.get(1) {
                            self.sessions.insert(p.path.clone(), (orbiters_projects::editor::Session::Open { pid: 4242 }, None));
                        }
                    }
                    "projects-setup-asks" | "projects-setup-said-done" => {
                        flow.request = Some("00000000-0000-4000-8000-000000000001".into());
                        flow.progress = Some(if name == "projects-setup-asks" {
                            let question = "Adding N4N0 replaces 1 texture your project already has, for every avatar and scene using them."; // i18n: not shown (My Avatar's own words, sample data of the screenshot scenes)
                            orbiters_projects::setup::Progress::Working { step: None, asks: Some(question.into()), held: true }
                        } else {
                            orbiters_projects::setup::Progress::Reached { version: String::new() }
                        });
                        self.sessions.insert(first.path.clone(), (orbiters_projects::editor::Session::Open { pid: 4242 }, None));
                    }
                    "projects-setup-long-wait" | "projects-n4n0-continue" => {
                        flow.request = Some("00000000-0000-4000-8000-000000000001".into());
                        flow.since = Instant::now().checked_sub(LOST_AFTER * 5).unwrap_or_else(Instant::now);
                    }
                    _ => {}
                }
                self.flow = Some(flow);
                if name == "projects-n4n0-continue" {
                    self.selected = Some(first.path.clone());
                } else {
                    self.modal = Some(Modal::Setup);
                }
            }
            _ => {}
        }
    }

    pub(super) fn stage_packages(&mut self, name: &str) {
        self.stage_package_sets(name);
        self.stage_waiting(name);
    }

    fn stage_package_sets(&mut self, name: &str) {
        let Some(first) = self.scan.projects.first().map(|p| p.path.clone()) else { return };
        if name == "projects-update-all" || name == "projects-updating-all" || name == "projects-card-updating-one" {
            let paths: Vec<std::path::PathBuf> = self.scan.projects.iter().filter(|p| p.registered).map(|p| p.path.clone()).collect();
            self.refresh_updates.set_fixture_packages(paths.clone());
            if name == "projects-updating-all" {
                if let Some(p) = self.scan.projects.iter().filter(|p| p.registered).nth(1) {
                    self.batch_running = Some(super::state::BatchRunning {
                        index: 2,
                        total: paths.len(),
                        current: p.path.clone(),
                        current_name: p.name.clone(),
                    });
                }
            } else if name == "projects-card-updating-one" {
                if let Some(p) = self.scan.projects.iter().find(|p| p.path == first) {
                    self.batch_running = Some(super::state::BatchRunning {
                        index: 1,
                        total: 1,
                        current: p.path.clone(),
                        current_name: p.name.clone(),
                    });
                }
            }
        }
        // Kept up to date by themselves: every project but one, and what was done in the one shown (`kept`).
        if name == "projects-update-all-kept" || name.starts_with("projects-updates-kept") {
            let paths: Vec<std::path::PathBuf> = self.scan.projects.iter().filter(|p| p.registered).map(|p| p.path.clone()).collect();
            self.refresh_updates.set_fixture_packages(paths);
            self.kept.choices.set_all(true);
            let failed = name == "projects-updates-kept-failed";
            let moved = |name: &str, from: &str, to: &str| orbiters_projects::keep::Moved { name: name.into(), from: from.into(), to: to.into() };
            self.kept.done.projects.insert(
                orbiters_projects::discovery::key(&first),
                orbiters_projects::keep::Done {
                    path: first.clone(),
                    name: "Alpha".into(), // i18n: not shown (a sample project)
                    at: 1_766_500_000,
                    moved: vec![moved("Modular Avatar", "1.13.0", "1.13.2"), moved("Orbiters Toolkit", "0.4.9", "0.4.10")], // i18n: not shown (sample packages)
                    failed: failed.then(|| orbiters_i18n::tr("Nothing was changed: the project's packages are as they were").to_string()),
                    reason: failed.then(|| orbiters_projects::keep_why::Why::NoAnswer { site: Some("github.com".into()) }), // i18n: not shown (a sample site)
                    again: false,
                },
            );
        }
        if name.starts_with("projects-updates") || name.starts_with("projects-update-all") || name.starts_with("projects-updating-all") || name == "projects-card-updating-one" || name.starts_with("projects-missing") || name.starts_with("projects-conflict") {
            // The package set of Enzo's screenshot: Orbiters' tools a patch behind, the SDK held by the tools pinning it.
            for (n, installed, versions) in [
                ("com.vrchat.avatars", "3.7.5", vec!["3.9.0", "3.8.2", "3.7.5"]),
                ("com.vrchat.base", "3.7.5", vec!["3.9.0", "3.8.2", "3.7.5"]),
                ("orbiters.toolkit", "0.4.10", vec!["0.4.11", "0.4.10", "0.4.9"]),
                ("orbiters.myavatar", "0.9.18", vec!["0.9.19", "0.9.18", "0.9.17"]),
                ("orbiters.mixer", "0.2.3", vec!["0.2.4", "0.2.3"]),
            ] {
                if let Some(p) = self.view.packages.iter_mut().find(|p| p.name == n) {
                    p.installed = Some(installed.into());
                    p.versions = versions.into_iter().map(Into::into).collect();
                }
            }
            let up = |n: &str, d: &str, from: &str, to: &str, also: Vec<Step>| {
                let mut steps = vec![step(n, d, Some(from), Some(to), None)];
                steps.extend(also);
                Update { name: n.into(), display_name: d.into(), from: from.into(), to: to.into(), sdk: false, steps }
            };
            let updates = Updates {
                updates: vec![
                    up("orbiters.mixer", "Mixer", "0.2.3", "0.2.4", vec![]),
                    up("orbiters.myavatar", "My Avatar", "0.9.18", "0.9.19", vec![step("orbiters.toolkit", "Orbiters Toolkit", Some("0.4.10"), Some("0.4.11"), None)]),
                    up("orbiters.toolkit", "Orbiters Toolkit", "0.4.10", "0.4.11", vec![]),
                ],
                held: vec![Held {
                    name: "com.vrchat.avatars".into(),
                    display_name: "VRChat SDK - Avatars".into(), // i18n: not shown (sample package and repository names of a screenshot scene)
                    version: "3.9.0".into(),
                    why: orbiters_i18n::tr!("conflicts with {packages}", packages = HOLDERS),
                }],
                all: Plan {
                    targets: vec![("orbiters.mixer".into(), "0.2.4".into()), ("orbiters.myavatar".into(), "0.9.19".into()), ("orbiters.toolkit".into(), "0.4.11".into())],
                    steps: vec![
                        step("orbiters.mixer", "Mixer", Some("0.2.3"), Some("0.2.4"), None),
                        step("orbiters.myavatar", "My Avatar", Some("0.9.18"), Some("0.9.19"), None),
                        step("orbiters.toolkit", "Orbiters Toolkit", Some("0.4.10"), Some("0.4.11"), None),
                    ],
                    left_out: vec![],
                },
            };
            self.updates = Some((first.clone(), Check { stable: updates.clone(), prerelease: updates, skipped: None }));
            self.selected = Some(first.clone());
            self.scroll_to_packages = name.starts_with("projects-updates") || name == "projects-card-updating-one";
            self.plan_open = name == "projects-updates-plan";
        }
        if name.starts_with("projects-missing") && name != "projects-missing-done" {
            let message = "Following dependencies are not found: dev.hai-vr.fuck-osc-config@=1.1.5, d4rkpl4y3r.d4rkavataroptimizer@=3.8.0, \
                           de.thryrallo.vrc.avatar-performance-tools@=1.3.7";
            self.error = Some(message.into());
            let mut card = super::missing_card::Card::from_error(message, Some((first.clone(), vpm::Change::Resolve))).expect("a missing packages error");
            if name == "projects-missing-found" || name == "projects-missing-adding" {
                let m = card.packages.clone();
                let found = |p: &missing::Missing, v: &str, r: &str, u: &str| missing::Found {
                    package: p.clone(),
                    version: v.into(),
                    repository: r.into(),
                    url: u.into(),
                    kind: missing::Kind::Known,
                    turn_on: None,
                };
                card.lookup = Some(Ok(missing::Lookup {
                    found: vec![
                        found(&m[0], "1.1.5", "Hai~ packages", "https://hai-vr.github.io/vpm-listing/index.json"), // i18n: not shown (sample package and repository names of a screenshot scene)
                        found(&m[1], "3.8.0", "d4rkpl4y3r packages", "https://d4rkc0d3r.github.io/vpm-repos/main.json"), // i18n: not shown (sample package and repository names of a screenshot scene)
                    ],
                    not_listed: vec![],
                    not_provided: vec![m[2].clone()],
                }));
            }
            card.fixture_looking = name == "projects-missing-looking";
            if name == "projects-missing-adding" {
                self.fixture_action = Some(tr!("Adding {n} repositories…", n = 2));
                self.adding_repositories = true;
            }
            self.missing = Some(card);
        }
        if name == "projects-missing-done" {
            for (n, d, v) in [
                ("dev.hai-vr.fuck-osc-config", "Fuck OSC Config", "1.1.5"), // i18n: not shown (sample package and repository names of a screenshot scene)
                ("d4rkpl4y3r.d4rkavataroptimizer", "d4rkAvatarOptimizer", "3.8.0"), // i18n: not shown (sample package and repository names of a screenshot scene)
                ("de.thryrallo.vrc.avatar-performance-tools", "Avatar Performance Tools", "1.3.7"), // i18n: not shown (sample package and repository names of a screenshot scene)
            ] {
                self.view.packages.push(vpm::Package { name: n.into(), display_name: d.into(), installed: Some(v.into()), versions: vec![v.into()], ..Default::default() });
            }
            self.view.packages.sort_by(|a, b| a.name.cmp(&b.name));
            self.scroll_to_packages = true;
        }
        if name.starts_with("projects-conflict") {
            let need = |n: &str, d: &str, v: &str, r: &str| coherent::Need { name: n.into(), display_name: d.into(), version: v.into(), range: r.into() };
            let mut plan = coherent::Plan {
                requested: vec![("com.vrchat.avatars".into(), "3.9.0".into())],
                conflicts: vec![coherent::Conflict {
                    name: "com.vrchat.avatars".into(),
                    display_name: "VRChat SDK - Avatars".into(), // i18n: not shown (sample package and repository names of a screenshot scene)
                    version: "3.9.0".into(),
                    needed_by: vec![
                        need("dev.hai-vr.fuck-osc-config", "Fuck OSC Config", "1.1.5", ">=3.1.0 <3.8.0-a"), // i18n: not shown (sample package and repository names of a screenshot scene)
                        need("dev.vrlabs.av3manager", "Av3Manager", "2.0.34", "3.2 - 3.7"), // i18n: not shown (sample package and repository names of a screenshot scene)
                        need("vrchat.blackstartx.gesture-manager", "Gesture Manager", "3.9.3", ">=3.5.2 <3.8.X"), // i18n: not shown (sample package and repository names of a screenshot scene)
                    ],
                }],
                ..Default::default()
            };
            if name == "projects-conflict-blocked" {
                plan.blockers = vec![coherent::Blocker {
                    name: "dev.hai-vr.fuck-osc-config".into(),
                    display_name: "Fuck OSC Config".into(), // i18n: not shown (sample package and repository names of a screenshot scene)
                    version: "1.1.5".into(),
                    dependency: "VRChat SDK - Avatars".into(), // i18n: not shown (sample package and repository names of a screenshot scene)
                    range: ">=3.1.0 <3.8.0-a".into(),
                    wanted: "3.9.0".into(),
                    removable: true,
                    embedded: None,
                }];
            } else if name == "projects-conflict-embedded" {
                // A package in development in the project's own Packages folder holds the change back.
                plan.requested = vec![("orbiters.mixer".into(), "0.3.0".into())];
                plan.conflicts = vec![coherent::Conflict {
                    name: "orbiters.mixer".into(),
                    display_name: "Mixer".into(), // i18n: not shown (sample package and repository names of a screenshot scene)
                    version: "0.3.0".into(),
                    needed_by: vec![need("orbiters.myworld", "My World", "0.1.0", ">=0.2.3 <0.3.0")], // i18n: not shown (sample package and repository names of a screenshot scene)
                }];
                plan.blockers = vec![coherent::Blocker {
                    name: "orbiters.myworld".into(),
                    display_name: "My World".into(), // i18n: not shown (sample package and repository names of a screenshot scene)
                    version: "0.1.0".into(),
                    dependency: "Mixer".into(), // i18n: not shown (sample package and repository names of a screenshot scene)
                    range: ">=0.2.3 <0.3.0".into(),
                    wanted: "0.3.0".into(),
                    removable: false,
                    embedded: Some("orbiters.myworld".into()),
                }];
            } else {
                plan.steps = vec![
                    step("com.vrchat.avatars", "VRChat SDK - Avatars", Some("3.7.5"), Some("3.9.0"), Some(tr("asked for"))), // i18n: not shown (sample package names of a screenshot scene)
                    step("com.vrchat.base", "VRChat SDK - Base", Some("3.7.5"), Some("3.9.0"), Some(&tr!("needed by {package} {version}", package = SDK, version = NEW_SDK))), // i18n: not shown (sample package names of a screenshot scene)
                    step("dev.hai-vr.fuck-osc-config", "Fuck OSC Config", Some("1.1.5"), Some("1.2.0"), Some(&accepts("1.1.5", ">=3.1.0 <3.8.0-a", "1.2.0"))), // i18n: not shown (sample package names of a screenshot scene)
                    step("dev.vrlabs.av3manager", "Av3Manager", Some("2.0.34"), Some("2.1.0"), Some(&accepts("2.0.34", "3.2 - 3.7", "2.1.0"))), // i18n: not shown (sample package names of a screenshot scene)
                    step("vrchat.blackstartx.gesture-manager", "Gesture Manager", Some("3.9.3"), Some("3.9.4"), Some(&accepts("3.9.3", ">=3.5.2 <3.8.X", "3.9.4"))), // i18n: not shown (sample package names of a screenshot scene)
                ];
                plan.install = plan.steps.iter().filter(|s| s.name != "com.vrchat.base").map(|s| (s.name.clone(), s.to.clone().unwrap_or_default())).collect();
            }
            self.conflict = Some(super::conflict::View { path: first.clone(), plan, solving: Default::default(), then: None });
            self.modal = Some(Modal::Conflict);
        }
        if name.starts_with("projects-unity") {
            self.selected = Some(first.clone());
            let session = match name {
                "projects-unity-closing" => Session::Closing { pid: 4242, asking: true, answered: false },
                "projects-unity-killing" => Session::Killing { pid: 4242 },
                _ => Session::Open { pid: 4242 },
            };
            self.sessions.insert(first.clone(), (session, None));
            if name == "projects-unity-kill" {
                self.kill_confirm = Some(first.clone());
            }
            self.scroll_to_packages = name == "projects-unity-bar";
        }
    }
}
