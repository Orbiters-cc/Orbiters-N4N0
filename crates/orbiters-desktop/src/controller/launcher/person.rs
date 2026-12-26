//! What a person's window reads and does beyond the profile itself (batch 1239): the groups they show, what they wear on
//! their profile, and leaving a group from the account's own one. Everything goes through the launcher's session, for the
//! account the window was pressed on and no other.

use super::*;
use orbiters_core::launcher::{Decoration, LeaveStep, Leaving, PersonGroup, PersonGroups, Worn};
use orbiters_core::vrchat_api::through::carry;
use orbiters_core::vrchat_api::{GroupFailure, GroupRefusal, NotLeft};
use orbiters_core::vrchat_store::{kind, Change, ONLY};

/// How long the groups someone shows are taken as they were read.
const GROUPS_FOR: Duration = Duration::from_secs(5 * 60);
const PEOPLE_KEPT: usize = 32;
const DECORATIONS_KEPT: usize = 256;
/// VRChat asking to wait (or its answer lost): tried again after it, this many times for one group. (A try starts by reading
/// where the account stands in the group: one that went through already is not sent again.)
const WAITS: u32 = 4;
const AFTER_LOST: u64 = 2;

/// What this part keeps ([`Runtime::person`]).
#[derive(Default)]
pub(super) struct Kept {
    /// The groups of the people last opened, by person: the account's own ones are what [`Controller::launcher_leave_group`]
    /// goes by.
    groups: HashMap<String, (Instant, Vec<PersonGroup>)>,
    /// Inventory template id → what is drawn of it (`None`: nothing that can be).
    decorations: HashMap<String, Option<Decoration>>,
    /// The groups being left, the first one next; one worker sends them.
    leaves: std::collections::VecDeque<Leave>,
    leaving: bool,
}

/// One group to leave, for the account it was pressed on.
#[derive(Clone)]
struct Leave {
    group: String,
    by: By,
    /// On a press: the worker that sends it is another thread ([`carry::pressed_if`]).
    pressed: bool,
}

impl Controller {
    /// Reads what only the window of `id` shows, while it is the profile open: their groups and what they wear.
    pub(super) fn launcher_profile_more(&self, id: &str, account: Option<&str>) {
        let Ok(Session { client, by }) = self.launcher_sender(account) else { return };
        let (epoch, request) = {
            let rt = self.launcher.locked();
            (rt.epoch, rt.profile_request)
        };
        let wanted = || {
            let rt = self.launcher.locked();
            rt.epoch == epoch && rt.profile_request == request && self.view().launcher.profile.as_ref().is_some_and(|p| p.friend.id == id)
        };
        let write = |f: &dyn Fn(&mut Profile)| {
            // Checked and written under the launcher's lock, as the profile itself.
            let rt = self.launcher.locked();
            if rt.epoch == epoch && rt.profile_request == request {
                self.publish_launcher(&by, |l| {
                    if let Some(p) = l.profile.as_mut().filter(|p| p.friend.id == id) {
                        f(p);
                    }
                });
            }
        };
        if !wanted() {
            return;
        }
        let own = by.user == id;
        if own {
            // What was left or refused the last time is over.
            self.publish_launcher(&by, |l| l.leaving.retain(|g| g.step.under_way()));
        }
        // (The account's own groups first: they are there to be left; else what shows without scrolling.)
        if own {
            self.launcher_person_groups(&client, id, &wanted, &write);
        } else {
            write(&|p| p.groups = PersonGroups::Reading);
        }
        self.launcher_person_worn(&client, id, &wanted, &write);
        if !own {
            self.launcher_person_groups(&client, id, &wanted, &write);
        }
    }

    fn launcher_person_groups(&self, client: &ClientLock, id: &str, wanted: &dyn Fn() -> bool, write: &dyn Fn(&dyn Fn(&mut Profile))) {
        let kept = self.launcher.locked().person.groups.get(id).filter(|(at, _)| at.elapsed() < GROUPS_FOR).map(|(_, g)| g.clone());
        if let Some(groups) = kept {
            return write(&|p| p.groups = PersonGroups::Shown(groups.clone()));
        }
        if !wanted() {
            return;
        }
        write(&|p| p.groups = PersonGroups::Reading);
        let read = client.detached("launcher_person_groups", |_| Ok(()), |c| Ok(c.person_groups(id))).unwrap_or_else(|_| Err(GroupFailure::Unavailable));
        match read {
            Ok(groups) => {
                {
                    let mut rt = self.launcher.locked();
                    if rt.person.groups.len() >= PEOPLE_KEPT {
                        rt.person.groups.retain(|_, (at, _)| at.elapsed() < GROUPS_FOR);
                        if rt.person.groups.len() >= PEOPLE_KEPT {
                            rt.person.groups.clear();
                        }
                    }
                    rt.person.groups.insert(id.to_string(), (Instant::now(), groups.clone()));
                }
                write(&|p| p.groups = PersonGroups::Shown(groups.clone()));
            }
            // (VRChat keeps them from this account: as good as none shown.)
            Err(GroupFailure::Forbidden | GroupFailure::NotFound) => write(&|p| p.groups = PersonGroups::Shown(Vec::new())),
            Err(f) => {
                let why = super::super::groups::api_text(f);
                write(&|p| p.groups = PersonGroups::Failed(why.clone()));
            }
        }
    }

    /// What they wear, by the ids their profile names: each template is read once a run.
    fn launcher_person_worn(&self, client: &ClientLock, id: &str, wanted: &dyn Fn() -> bool, write: &dyn Fn(&dyn Fn(&mut Profile))) {
        let Some(ids) = self.launcher.locked().profiles.get(id).map(|(_, public, user, _)| {
            let (public, user) = (launcher_feed::decorations(public), launcher_feed::decorations(user));
            [public.icon_frame.or(user.icon_frame), public.nameplate.or(user.nameplate), public.effect.or(user.effect)]
        }) else {
            return;
        };
        let mut found: [Option<Decoration>; 3] = Default::default();
        for (template, slot) in ids.into_iter().zip(&mut found) {
            let Some(template) = template else { continue };
            let kept = self.launcher.locked().person.decorations.get(&template).cloned();
            if let Some(kept) = kept {
                *slot = kept;
                continue;
            }
            if !wanted() {
                return;
            }
            let read = client.detached("launcher_decoration", |_| Ok(()), |c| c.inventory_template_decoration(&template));
            let known = match read {
                Ok(d) => Some(d),
                Err(Error::NotFound | Error::InvalidResponse) => None,
                // (A passing reason: asked again with the next window.)
                Err(_) => continue,
            };
            let mut rt = self.launcher.locked();
            if rt.person.decorations.len() >= DECORATIONS_KEPT {
                rt.person.decorations.clear();
            }
            rt.person.decorations.insert(template, known.clone());
            *slot = known;
        }
        let [icon_frame, nameplate, effect] = found;
        let worn = Worn { icon_frame, nameplate, effect };
        if worn != Worn::default() {
            write(&|p| p.worn = worn.clone());
        }
    }

    /// Leaves `group` with `account`, the one signed in: behind the groups asked for before it, one at a time, at VRChat's
    /// pace. Every way to leave a group from here is this one. Only one its own list shows, never one it owns; who owns it is
    /// read again right before it is sent ([`Client::leave_group`]). How it goes is in [`LauncherState::leaving`].
    pub(super) fn launcher_leave_group(self: &Shared, group: &str, account: Option<&str>) -> Option<Notice> {
        let by = match self.launcher_sender(account) {
            Ok(session) => session.by,
            Err(why) => return Some(why),
        };
        if let Some(why) = self.view().vrchat_login.through.as_ref().and_then(|t| t.why_not()) {
            return Some(Notice::Error(why.into()));
        }
        let first = {
            let mut rt = self.launcher.locked();
            let listed = rt.person.groups.get(&by.user).is_some_and(|(_, groups)| groups.iter().any(|g| g.id == group && g.leavable(&by.user)));
            if !listed {
                return Some(Notice::Error(tr("You own this group, or it is no longer on your list: nothing was sent.").into()));
            }
            let under_way = self.view().launcher.leaving.iter().any(|l| l.group == group && l.step.under_way());
            if under_way {
                return None;
            }
            rt.person.leaves.push_back(Leave { group: group.to_string(), by: by.clone(), pressed: carry::is_pressed() });
            self.launcher_leaving(&by, group, LeaveStep::Waiting);
            !std::mem::replace(&mut rt.person.leaving, true)
        };
        if first {
            self.launcher_leave_all();
        }
        None
    }

    fn launcher_leaving(&self, by: &By, group: &str, step: LeaveStep) {
        self.publish_launcher(by, |l| match l.leaving.iter_mut().find(|g| g.group == group) {
            Some(g) => g.step = step,
            None => l.leaving.push(Leaving { group: group.to_string(), step }),
        });
    }

    /// Sends what is queued until nothing is.
    fn launcher_leave_all(self: &Shared) {
        /// (A send that panics must not keep the next ones waiting for ever.)
        struct Over<'a>(&'a Controller);
        impl Drop for Over<'_> {
            fn drop(&mut self) {
                self.0.launcher.locked().person.leaving = false;
            }
        }
        let over = Over(self);
        loop {
            let next = {
                let mut rt = self.launcher.locked();
                let next = rt.person.leaves.pop_front();
                if next.is_none() {
                    // Under the lock: one pressed from here on starts a worker of its own.
                    rt.person.leaving = false;
                }
                next
            };
            let Some(leave) = next else {
                std::mem::forget(over);
                return;
            };
            let step = self.launcher_leave_one(&leave);
            if let LeaveStep::Refused(why) = &step {
                // Said on its card; elsewhere when their window is closed by now.
                let view = self.view();
                if view.launcher.profile.as_ref().is_none_or(|p| p.friend.id != leave.by.user) && self.launcher_sender(Some(&leave.by.user)).is_ok() {
                    let name = self.launcher.locked().person.groups.get(&leave.by.user).and_then(|(_, g)| g.iter().find(|g| g.id == leave.group).map(|g| g.name.clone())).unwrap_or_default();
                    self.notify(super::super::NoticeKind::Error, orbiters_i18n::tr!("Still in {group}: {why}", group = name, why = why));
                }
            }
            self.launcher_leaving(&leave.by, &leave.group, step);
        }
    }

    fn launcher_leave_one(&self, Leave { group, by, pressed }: &Leave) -> LeaveStep {
        for waited in 0..=WAITS {
            // Still that account's session (it may have changed while this one waited), and still running.
            let client = match self.launcher_sender(Some(&by.user)) {
                Ok(s) if s.by.stamp.same(&by.stamp) => s.client,
                _ => return LeaveStep::Refused(tr("The account changed: nothing was sent.").into()),
            };
            self.launcher_leaving(by, group, LeaveStep::Sending);
            let left = client.detached(
                "launcher_leave_group",
                |c| if c.signed_in_user_id() == Some(by.user.as_str()) { Ok(()) } else { Err(Error::Unauthorized) },
                // (Where the account stands is read before it: anew, also through another computer.)
                |c| Ok(carry::pressed_if(*pressed, || carry::afresh(|| c.leave_group(group)))),
            );
            let why = match left {
                Ok(Ok(())) => {
                    log_info!("a group was left, on the person's press"); // i18n: not shown (a log line)
                    self.launcher_left(&by.user, group);
                    return LeaveStep::Left;
                }
                Ok(Err(why)) => why,
                Err(e) => return LeaveStep::Refused(error_text(&e)),
            };
            let wait = match &why {
                NotLeft::Api(GroupFailure::RateLimited(seconds), _) => Some(*seconds),
                // Through another computer it is asked for once: that one looked for the answer already.
                NotLeft::Api(GroupFailure::Unknown, _) if !client.locked_as("launcher_leave_group").goes_through() => Some(AFTER_LOST),
                _ => None,
            };
            if let Some(seconds) = wait.filter(|_| waited < WAITS) {
                self.launcher_leaving(by, group, LeaveStep::Waiting);
                if self.launcher_waits(Duration::from_secs(seconds)) {
                    continue;
                }
            }
            log_info!("a group was not left: {why}", why = why_code(&why)); // i18n: not shown (a log line)
            return LeaveStep::Refused(not_left(&why));
        }
        LeaveStep::Refused(not_left(&NotLeft::Api(GroupFailure::Unavailable, None)))
    }

    /// Waits as long as VRChat asks to; false when Orbiters quits meanwhile.
    fn launcher_waits(&self, long: Duration) -> bool {
        #[cfg(test)]
        {
            let _ = long;
            self.groups_forget_waits_for_tests();
            return !self.quitting.load(Ordering::Relaxed);
        }
        #[cfg(not(test))]
        {
            let until = Instant::now() + long + Duration::from_millis(500);
            while Instant::now() < until {
                if self.quitting.load(Ordering::Relaxed) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            true
        }
    }

    /// `user` is no longer in `group`: out of what is kept of their groups.
    fn launcher_left(&self, user: &str, group: &str) {
        if let Some((_, groups)) = self.launcher.locked().person.groups.get_mut(user) {
            groups.retain(|g| g.id != group);
        }
        // Explore reads the account's own groups again.
        let scope = super::super::vrchat_data::Scope::of(&self.view());
        if let Some(account) = scope.account().filter(|_| scope.vrchat_user() == Some(user)) {
            self.kept_with(&account, |s| s.write(&[Change::Drop { kind: kind::EXPLORE, id: ONLY.into() }]));
        }
    }

    /// What is kept of people goes with the account ([`Controller::launcher_look`]).
    pub(super) fn launcher_forget_people(rt: &mut Runtime) {
        rt.person.groups.clear();
        rt.person.decorations.clear();
    }
}

/// Why the account is still in the group, in the page's language: VRChat's own words first when it gave some.
fn not_left(why: &NotLeft) -> String {
    match why {
        NotLeft::Owner => tr("You own this group, or VRChat did not say who does: nothing was sent.").into(),
        NotLeft::Api(_, Some(GroupRefusal { words, .. })) if !words.trim().is_empty() => orbiters_i18n::tr!("VRChat refused: “{words}”", words = words.trim()),
        NotLeft::Api(GroupFailure::Forbidden, _) => tr("VRChat did not let you leave this group.").into(),
        NotLeft::Api(f, _) => super::super::groups::api_text(*f),
    }
}

/// For the log: never VRChat's words, which may name the group.
fn why_code(why: &NotLeft) -> String {
    match why {
        NotLeft::Owner => "its owner, or unknown".into(), // i18n: not shown (a log line)
        NotLeft::Api(f, said) => format!("{f:?} {}", said.as_ref().map_or(0, |r| r.status)), // i18n: not shown (a log line)
    }
}
