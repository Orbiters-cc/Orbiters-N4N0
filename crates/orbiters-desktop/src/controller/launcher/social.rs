use super::*;
use orbiters_core::vrchat_api::through::carry;

impl Controller {
    /// What Home sends. Runs on its own thread; the outcome shows in `launcher.notice` for a few seconds, and an action
    /// that could not be done is said in the app's toast too. `pressed`: a person did press it, there and then: only that may go
    /// through another of their computers.
    pub fn launcher_action(self: &Shared, action: Action, pressed: bool) {
        self.launcher_action_then(action, pressed, |_, _| {});
    }

    /// The same, and `then` is given its outcome on that thread (none: it had nothing to say).
    pub(in crate::controller) fn launcher_action_then(self: &Shared, action: Action, pressed: bool, then: impl FnOnce(&Shared, Option<&Notice>) + Send + 'static) {
        let ctl = self.clone();
        // Its outcome is said to the member who asked for it.
        let asked = self.vrchat_now();
        // What it changes for the member's other devices goes under the Orbiters sign-in of the press (My devices, VERIFY5 B1).
        let stamp = self.devices_stamp();
        std::thread::Builder::new().name("launcher-action".into()).spawn(move || {
            let outcome = carry::pressed_if(pressed, || ctl.launcher_do_as(action, stamp));
            then(&ctl, outcome.as_ref());
            let Some(notice) = outcome else { return };
            ctl.launcher_notice(asked.as_ref(), notice.clone());
            std::thread::sleep(NOTICE_FOR);
            ctl.launcher_notice_over(asked.as_ref(), &notice);
        }).or_log("a thread could not be started");
    }

    /// An action's outcome, for the member who `asked` for it: into the state, and when it failed, into the toast as well.
    pub(in crate::controller) fn launcher_notice(&self, asked: Option<&Stamp>, notice: Notice) {
        let still = match (asked, self.vrchat_now()) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(&b),
            _ => false,
        };
        if let (true, Notice::Error(text) | Notice::Failed { text, .. }) = (still, &notice) {
            self.notify(super::super::NoticeKind::Error, text.clone());
        }
        self.publish_notice(asked, |_| Some(Some(notice)));
    }

    /// The outcome's time is over: gone from the state, unless another action's replaced it.
    pub(in crate::controller) fn launcher_notice_over(&self, asked: Option<&Stamp>, notice: &Notice) {
        self.publish_notice(asked, |shown| (shown == Some(notice)).then_some(None));
    }

    pub(in crate::controller) fn launcher_do(self: &Shared, action: Action) -> Option<Notice> {
        let stamp = self.devices_stamp();
        self.launcher_do_as(action, stamp)
    }

    /// [`Self::launcher_do`] with the My devices stamp taken at the press.
    pub(in crate::controller) fn launcher_do_as(self: &Shared, action: Action, stamp: Option<super::super::devices::DevicesStamp>) -> Option<Notice> {
        // The account the press was made on (the page names it); none, or one bound twice: nothing is sent for it.
        let (account, action) = match action {
            Action::As { account, action } if !matches!(*action, Action::As { .. }) => (Some(account), *action),
            Action::As { .. } => return Some(changed_account()),
            action => (None, action),
        };
        let account = account.as_deref();
        match action {
            Action::Play { mode, destination } => {
                let bound = match destination.as_ref().map(|place| self.launcher_made(place, account, None)).transpose() {
                    Ok(bound) => bound.unwrap_or(false),
                    Err(refused) => return Some(refused),
                };
                Some(self.launcher_run(Errand { bound, ..Errand::plain(mode, None).to(destination, account) }))
            }
            Action::PlayOn { mode, profile } => Some(self.launcher_run(Errand::plain(mode, Some(profile)))),
            // Home's Where (REQUEST20 2): the chosen profile, right into the chosen instance.
            Action::PlayAt { mode, profile, destination } => {
                let bound = match self.launcher_made(&destination, account, Some(profile)) {
                    Ok(bound) => bound,
                    Err(refused) => return Some(refused),
                };
                Some(self.launcher_run(Errand { bound, ..Errand::plain(mode, Some(profile)).to(Some(destination), account) }))
            }
            Action::JoinRunning { mode, destination } => {
                let bound = match self.launcher_made(&destination, account, None) {
                    Ok(bound) => bound,
                    Err(refused) => return Some(refused),
                };
                Some(self.launcher_run(Errand { bound, running_only: true, ..Errand::plain(mode, None).to(Some(destination), account) }))
            }
            // The account's own profile: REQUEST15 7b.
            Action::EditProfile(edit) => self.launcher_edit_mine(edit, account),
            Action::ListPictures(kind) => {
                self.launcher_list_pictures(kind, account);
                None
            }
            Action::AccountEmojis => {
                self.launcher_account_emojis(account);
                None
            }
            Action::ReadMine => {
                if let Ok(session) = self.launcher_sender(account) {
                    self.launcher_read_mine(&session);
                }
                None
            }
            Action::AcceptInvite { invite, mode } => Some(self.launcher_accept(&invite, Errand::plain(mode, None), account, stamp)),
            Action::AcceptInviteOn { invite, mode, profile } => Some(self.launcher_accept(&invite, Errand::plain(mode, Some(profile)), account, stamp)),
            Action::AcceptInviteRunning { invite, mode } => Some(self.launcher_accept(&invite, Errand { running_only: true, ..Errand::plain(mode, None) }, account, stamp)),
            Action::Dismiss { id } => {
                self.launcher_dismiss(&id, account, stamp);
                None
            }
            Action::DismissBoops { ids } => {
                self.launcher_dismiss_boops(&ids, account, stamp);
                None
            }
            Action::UndoDismiss { ids } => {
                self.launcher_undo_dismiss(&ids);
                None
            }
            Action::RequestInvite { to } => Some(self.launcher_send(false, &to, None, account)),
            Action::Boop { to, emoji } => Some(self.launcher_send(true, &to, emoji.as_deref(), account)),
            Action::SetNote { to, note } => Some(self.launcher_set_note(&to, &note, account)),
            // Social (batch 1201 D): an invite into the instance the account is in, a request with its message.
            Action::Invite { to, message } => Some(self.launcher_invite_with(&to, true, message.as_deref(), None, account)),
            Action::RequestInviteSaying { to, message } => Some(self.launcher_invite_with(&to, false, Some(&message), None, account)),
            // Round 3: with a picture (VRChat Plus), read and made ready here on this press only.
            Action::InviteWithPicture { to, invite, message, picture } => Some(self.launcher_invite_with(&to, invite, message.as_deref(), Some(&picture), account)),
            Action::As { .. } => Some(changed_account()),
            Action::OpenProfile { id } => {
                self.launcher_profile(&id, None, account);
                None
            }
            Action::OpenPerson { id, name } => {
                self.launcher_profile(&id, Some(&name), account);
                None
            }
            Action::ProfileMore { id } => {
                self.launcher_profile_more(&id, account);
                None
            }
            Action::LeaveGroup { group } => self.launcher_leave_group(&group, account),
            Action::JoinAgain => {
                let kept = self.launcher.locked().kept.clone()?;
                // (A press of its own, whatever the one before it was.)
                let errand = Errand { again: true, running_only: false, pressed: carry::is_pressed(), ..kept };
                // Its card is back: accepted as from there.
                let back = errand.invite.clone().filter(|id| self.view().launcher.invites.iter().any(|i| i.id == *id));
                Some(match (back, errand.account.clone()) {
                    (Some(invite), Some(account)) => self.launcher_accept(&invite, errand, Some(&account), stamp),
                    _ => self.launcher_run(errand),
                })
            }
            Action::ForgetJoining => {
                {
                    let mut rt = self.launcher.locked();
                    rt.kept = None;
                    rt.arriving = None;
                    rt.pending = rt.pending.take().filter(|pending| !pending.proof);
                }
                self.joining_goes(None);
                None
            }
            Action::ForgetProfile { profile } => (profile != 0).then(|| self.launcher_forget_profile(profile)).flatten(),
            Action::OpenEngine => {
                let machine = self.launcher_machine_now();
                // Opened to download VRChat in it: the game is played once it is there.
                if machine.by_hand() && !machine.engine_missing() && !machine.installed() {
                    let mut rt = self.launcher.locked();
                    rt.play_when_ready = Some(Instant::now());
                    rt.queued = None;
                }
                machine.open_engine().err().map(Notice::Error)
            }
            Action::InstallEngine { profile } => match orbiters_core::vrchat_launch::main_profile(u64::from(profile)) {
                Some(profile) => self.launcher_install_engine(profile),
                None => Some(Notice::Error(tr("VRChat does not know this profile.").into())),
            },
            Action::RestartLostGame { session } => {
                let machine = self.launcher_machine_now();
                // The session the press was made on, never whichever lost its picture since.
                if machine.picture_lost().as_deref() != Some(session.as_str()) {
                    return Some(Notice::Error(tr("VRChat draws again, or is no longer the one Home started: nothing was done.").into()));
                }
                self.addon_yields_start();
                let ctl = self.clone();
                let asked = self.vrchat_now();
                let pressed = carry::is_pressed();
                std::thread::Builder::new().name("launcher-restart-lost".into()).spawn(move || {
                    // Its account is the one signed in; its place goes with the start or is delivered after it, by the profiles there
                    // are now, however it went the first time.
                    let (after, with_it) = (Mutex::new(None), Mutex::new(None));
                    let may = |launch: &HomeLaunch| {
                        if launch.account.as_deref().is_some_and(|account| !ctl.launcher_live(Some(account))) {
                            return Err(tr("The account VRChat was started with is no longer the one signed in: press Play to start it on this one.").to_string());
                        }
                        *after.locked() = None;
                        *with_it.locked() = None;
                        let Some(place) = launch.place() else { return Ok(launch.args.clone()) };
                        let profile = orbiters_core::vrchat_launch::profile_of(&launch.args);
                        let errand = Errand { bound: launch.bound, asked: asked.clone(), pressed, ..Errand::plain(if launch.vr.is_some() { LaunchMode::Vr } else { LaunchMode::Desktop }, Some(profile)).to(Some(place.clone()), launch.account.as_deref()) };
                        let mut args = launch.without_place();
                        match ctl.launcher_start_way(machine.as_ref(), &errand, profile) {
                            Way::Direct => {
                                args.push(orbiters_core::vrchat_launch::link(&place.world_id, &place.instance_id));
                                *with_it.locked() = Some(place);
                                Ok(args)
                            }
                            Way::AfterProof => {
                                *after.locked() = Some(errand);
                                Ok(args)
                            }
                            _ => Err(tr("This place is private: sign in to VRChat in Settings to go there.").to_string()),
                        }
                    };
                    match machine.restart_lost(&session, &may) {
                        Ok(()) => {
                            if let Some(errand) = after.locked().take() {
                                ctl.launcher_join_after(machine.as_ref(), errand, Vec::new());
                            }
                            if let Some(place) = with_it.locked().take() {
                                ctl.launcher_went_with_it(&place);
                            }
                            *ctl.launcher_started.locked() = Some(Instant::now());
                            let profile = machine.newest_profile().unwrap_or(0);
                            let mode = if machine.as_mac().is_some_and(MacMachine::newest_in_headset) { LaunchMode::Vr } else { LaunchMode::Desktop };
                            ctl.publish_machine(|m| starting_on(m, profile, mode));
                            ctl.notify(super::super::NoticeKind::Success, tr("VRChat is starting again.").to_string());
                        }
                        Err(why) => ctl.launcher_notice(asked.as_ref(), Notice::Error(why)),
                    }
                    ctl.launcher_game(machine.as_ref());
                }).or_log("a thread could not be started");
                None
            }
            Action::RepairEngine => {
                let machine = self.launcher_machine_now();
                {
                    let mut rt = self.launcher.locked();
                    if rt.repairing.is_some() || machine.engine_problem().is_none() {
                        return None;
                    }
                    rt.repairing = Some(None);
                }
                self.launcher_game(machine.as_ref());
                let ctl = self.clone();
                let asked = self.vrchat_now();
                std::thread::Builder::new().name("launcher-repair-engine".into()).spawn(move || {
                    let step = |percent: Option<u8>| {
                        ctl.launcher.locked().repairing = Some(percent);
                        ctl.publish_machine(|m| {
                            if let Some(t) = &mut m.engine_trouble {
                                t.percent = percent;
                            }
                        });
                    };
                    let done = machine.repair_engine(&step, &ctl.quitting);
                    ctl.launcher.locked().repairing = None;
                    ctl.launcher_game(machine.as_ref());
                    match done {
                        Ok(()) => ctl.notify(super::super::NoticeKind::Success, tr("What runs VRChat was repaired: press Play.").to_string()),
                        Err(why) => ctl.launcher_notice(asked.as_ref(), Notice::Error(why)),
                    }
                }).or_log("a thread could not be started");
                None
            }
            Action::LookVr => {
                self.launcher_look_vr();
                None
            }
            Action::VrJob(job) => {
                self.launcher_vr_job(job);
                None
            }
            Action::PairVr => {
                self.launcher_pair_vr();
                None
            }
            Action::PairVrCode(code) => {
                self.launcher_pair_code(code);
                None
            }
            Action::StopPairVr => {
                self.launcher_stop_pair_vr();
                None
            }
            Action::ForgetVr { id } => {
                self.launcher_forget_vr(id);
                None
            }
            Action::CloseForVr => self.launcher_close_for_vr(),
            Action::StopVrStart => {
                self.launcher_stop_vr_start();
                None
            }
            Action::StartAgain => self.anticheat_again(),
            Action::GiveUpStart => {
                self.anticheat_forget();
                None
            }
            Action::RepairAntiCheat => self.launcher_machine_now().repair_anticheat().err().map(Notice::Error),
            Action::SetAsideRecord { file } => {
                let machine = self.launcher_machine_now();
                match machine.set_aside(&file) {
                    Ok(aside) => {
                        self.notify(super::super::NoticeKind::Success, tr!("The damaged record was set aside: {path}", path = aside));
                        // Home shows the records as they are now.
                        self.launcher_game(machine.as_ref());
                        None
                    }
                    Err(why) => Some(Notice::Error(why)),
                }
            }
            Action::CloseProfile => {
                self.forget_launcher(|l| l.profile = None);
                None
            }
            Action::Refresh => {
                {
                    let mut rt = self.launcher.locked();
                    rt.loaded_at = None;
                    rt.retry_at = None;
                    rt.notes.again();
                    // Its live updates too, where they wait for this computer's network (a wait VRChat's answer began stands).
                    rt.pipeline_waiting.try_now();
                }
                // A list that waits for Orbiters or for VRChat to answer the saved session: those are asked again now too.
                self.vrchat_try_again();
                self.rests.wake("launcher");
                None
            }
        }
    }


    /// Hides an invite, a request or a boop here; an invite or a request is hidden at VRChat too (nobody is told).
    pub(super) fn launcher_dismiss(&self, id: &str, account: Option<&str>, stamp: Option<super::super::devices::DevicesStamp>) {
        // A press made on another account's list changes nothing of the list on show (nor the kept dismissals).
        let shown = match &self.view().launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        if shown.is_some() && shown.as_deref() != account {
            return;
        }
        // A signed-in list's dismissal is kept (30 days) only while that account is still the one signed in: a list left on
        // show for a moment after a sign-out or a switch changes nothing (REQUEST15 third pass, blocker 2).
        if shown.is_some() && !self.launcher_live(account) {
            return;
        }
        // `stamp`: the Orbiters sign-in of the press, taken when it was made and carried to the end (My devices, B1).
        let was_invite = self.view().launcher.invites.iter().any(|i| i.id == id);
        // A copy's invites and requests (VRCX / VRCNext, stream V round 2) are read again from their files: kept put away too.
        let copy = matches!(self.view().launcher.source, Source::Database { .. });
        if self.view().launcher.boops.iter().any(|b| b.id == id) || (copy && was_invite) {
            // Put away on the member's other devices too (My devices), kept for them BEFORE it is kept here; not kept (said):
            // nothing is put away here either, so the two never disagree after a crash (VERIFY5 B3).
            if !self.devices_dismissed(id, stamp.clone()) {
                return;
            }
            // VRChat lists a boop again at each full read (and VRCX's and VRCNext's copies keep it): remembered here, on disk, so
            // that it does not come back, after a restart too (batch 1203).
            let boop = self.view().launcher.boops.iter().find(|b| b.id == id).cloned();
            let mut rt = self.launcher.locked();
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            dismissed.add(account.unwrap_or_default(), id, boop.as_ref(), now());
            save_dismissed(dismissed);
            drop(rt);
        }
        // Hidden on the other devices too, kept for them BEFORE anything here or at VRChat (B3), under the press's sign-in (B1);
        // done at VRChat by another device only where the person switched that on. Not kept (said): nothing is done.
        if was_invite && !self.devices_invite_hidden(id, false, account.map(str::to_string), stamp.clone()) {
            return;
        }
        self.forget_launcher(|l| {
            l.invites.retain(|i| i.id != id);
            l.boops.retain(|b| b.id != id);
        });
        if was_invite && self.launcher_hide_at_vrchat(id, account) {
            self.devices_invite_hidden(id, true, account.map(str::to_string), stamp);
        }
    }

    /// "Dismiss all" (batch 1203): the boops `ids` listed now put away here as each one's cross would, in one write; kept a moment for
    /// its Undo. A press made on another account's list does nothing. With My devices on, each goes to the other devices as a cross
    /// would; one that could not be kept for them stays (as with its cross).
    pub(super) fn launcher_dismiss_boops(&self, ids: &[String], account: Option<&str>, stamp: Option<super::super::devices::DevicesStamp>) {
        let shown = match &self.view().launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        if (shown.is_some() && shown.as_deref() != account) || (shown.is_some() && !self.launcher_live(account)) {
            return;
        }
        let listed: Vec<orbiters_core::launcher::Boop> = self.view().launcher.boops.iter().filter(|b| ids.contains(&b.id)).cloned().collect();
        let gone: Vec<orbiters_core::launcher::Boop> = listed.into_iter().filter(|b| self.devices_dismissed(&b.id, stamp.clone())).collect();
        if gone.is_empty() {
            return;
        }
        {
            let mut rt = self.launcher.locked();
            let at = now();
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            for b in &gone {
                dismissed.add(account.unwrap_or_default(), &b.id, Some(b), at);
            }
            save_dismissed(dismissed);
            rt.undo = Some((gone.clone(), Instant::now(), self.view().launcher.source.clone()));
        }
        let ids: Vec<&str> = gone.iter().map(|b| b.id.as_str()).collect();
        self.forget_launcher(|l| l.boops.retain(|b| !ids.contains(&b.id.as_str())));
    }

    /// "Dismiss all"'s Undo: what it just put away, back on the list and no longer kept as put away, within [`UNDO_FOR`]. (With My devices
    /// on, the other devices keep them put away: there is no taking back there.)
    pub(super) fn launcher_undo_dismiss(&self, ids: &[String]) {
        let (back, source) = {
            let mut rt = self.launcher.locked();
            let Some((boops, at, source)) = rt.undo.take() else { return };
            if at.elapsed() > UNDO_FOR {
                return;
            }
            let (back, keep): (Vec<_>, Vec<_>) = boops.into_iter().partition(|b| ids.contains(&b.id));
            if !keep.is_empty() {
                rt.undo = Some((keep, at, source.clone()));
            }
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            dismissed.remove(&back);
            save_dismissed(dismissed);
            (back, source)
        };
        if !back.is_empty() {
            self.publish_boops_back(&source, &back);
        }
    }

    /// Takes out of `list` the boops put away here: the list kept from the last run, before it shows (batch 1203: nothing flashes back).
    pub(in crate::controller) fn launcher_without_dismissed(&self, list: &mut LauncherState) {
        let mut rt = self.launcher.locked();
        let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
        list.boops.retain(|b| !dismissed.has_boop(b));
    }

    /// Whether this computer has a session to hide something at VRChat as `account` (nothing is sent).
    pub(in crate::controller) fn launcher_can_hide_at_vrchat(&self, account: &str) -> bool {
        #[cfg(test)]
        if HIDE_SPY.with(|s| s.borrow().is_some()) {
            return true;
        }
        // Through another computer: that one has the session, and hides it itself.
        self.launcher_sender(Some(account)).is_ok_and(|session| !session.client.locked().goes_through())
    }

    /// Hides the invite or request `id` at VRChat (nobody is told), when this computer has a session for `account`. Whether it went.
    pub(in crate::controller) fn launcher_hide_at_vrchat(&self, id: &str, account: Option<&str>) -> bool {
        #[cfg(test)]
        if HIDE_SPY.with(|s| s.borrow_mut().as_mut().map(|v| v.push((id.to_string(), account.unwrap_or_default().to_string()))).is_some()) {
            return true;
        }
        match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => send_as(&session.client, account, |c| c.hide_notification(id)).is_ok(),
            _ => false,
        }
    }

    /// [`Self::launcher_hide_at_vrchat`] admitted by `admit` INSIDE VRChat's client lock, right before the request leaves (My
    /// devices, the hide switch on: consent and the actor checked at the last moment, VERIFY5).
    pub(in crate::controller) fn launcher_hide_at_vrchat_if(&self, id: &str, account: Option<&str>, admit: &dyn Fn() -> bool) -> bool {
        #[cfg(test)]
        if HIDE_SPY.with(|s| s.borrow().is_some()) {
            return admit() && self.launcher_hide_at_vrchat(id, account);
        }
        match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => send_as_if(&session.client, account, admit, |c| c.hide_notification(id)).is_ok(),
            _ => false,
        }
    }

    /// Boops put away on another of the member's devices (My devices): kept put away here as if done here.
    /// Whether they were kept (the file written): only then does My devices acknowledge them (B3).
    pub(in crate::controller) fn launcher_dismissed_elsewhere(&self, ids: &[String]) -> bool {
        let saved = {
            let view = self.view();
            let account = super::super::social::account_of(&view).unwrap_or_default().to_string();
            let mut rt = self.launcher.locked();
            let at = now();
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            for id in ids {
                dismissed.add(&account, id, view.launcher.boops.iter().find(|b| &b.id == id), at);
            }
            save_dismissed(dismissed)
        };
        self.forget_launcher(|l| l.boops.retain(|b| !ids.contains(&b.id)));
        saved
    }

    /// Whether `account` is the one VRChat is used as right now (the session here or on the computer VRChat is used through, not
    /// the list on show). Never waits for what VRChat is being asked: it is looked at while a start is held. It says whose press
    /// may still go on, not that anything can be sent: that is [`Self::launcher_sender`]'s to say.
    pub(super) fn launcher_live(&self, account: Option<&str>) -> bool {
        let Some(account) = account else { return false };
        match self.vrchat_used_as_now() {
            Some(now) => now == account,
            // Stream V round 2: no session here, and the list on show is VRCX's / VRCNext's copy of that account, followed now.
            None => self.launcher_copy_of(account),
        }
    }

    /// Whether the list on show is VRCX's or VRCNext's followed copy of `account` (stream V).
    pub(super) fn launcher_copy_of(&self, account: &str) -> bool {
        matches!(&self.view().launcher.source, Source::Database { following: true, account: a, .. } if a == account && !a.is_empty())
    }

    pub(super) fn launcher_send(&self, boop: bool, to: &str, emoji: Option<&str>, account: Option<&str>) -> Notice {
        let kind = if boop { SentKind::Boop } else { SentKind::RequestInvite };
        // Refused before anything left: keyed, so that the page takes back its "Sent" for this person.
        let failed = |n: Notice| match n {
            Notice::Error(text) => Notice::Failed { to: to.into(), action: kind, text },
            other => other,
        };
        let (session, account) = match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => (session, account),
            (Err(notice), _) => return failed(notice),
            (Ok(_), None) => return failed(changed_account()),
        };
        let at = now();
        let taken = self.launcher.locked().cooldowns.take(boop, to, at);
        if let Err(until) = taken {
            return Notice::CoolingDown { to: to.into(), until };
        }
        // With the press's account only; the client is held by nobody while VRChat answers.
        let still = self.launcher_still_friend(account, to);
        let sent = match sent_if(&session.client, account, &still, |c| if boop { c.boop(to, emoji) } else { c.request_invite(to) }) {
            Ok(()) => Ok(()),
            Err(Unsent::Failed(e)) => Err(e),
            Err(unsent) => {
                self.launcher.locked().cooldowns.release(boop, to);
                return failed(match unsent {
                    Unsent::Dropped => Notice::Error(tr("Not in your friends list").into()),
                    _ => changed_account(),
                });
            }
        };
        let notice = match sent {
            Ok(()) => {
                // Social's history of this friend (batch 1201 D).
                let kind = if boop { orbiters_core::social::Kind::Boop { emoji: emoji.map(str::to_string) } } else { orbiters_core::social::Kind::Request { message: String::new(), photo: None } };
                self.social_sent(account, to, kind);
                Notice::Sent { to: to.into(), action: if boop { SentKind::Boop } else { SentKind::RequestInvite } }
            }
            Err(e) => {
                // Not sent (refused or never left): the person may try again at once. A maybe-sent keeps its cool-down.
                if !matches!(e, Error::OutcomeUnknown) {
                    self.launcher.locked().cooldowns.release(boop, to);
                }
                Notice::Failed { to: to.into(), action: if boop { SentKind::Boop } else { SentKind::RequestInvite }, text: error_text(&e) }
            }
        };
        let cooldowns = self.launcher.locked().cooldowns.clone();
        self.publish_launcher(&session.by, |l| cooldowns.mark(&mut l.friends, now()));
        self.change_coming(&session.by, |coming| cooldowns.mark(&mut coming.friends, now()));
        notice
    }

    /// Asked right before something goes to `to`: whether they are still a friend of `account`'s, when they were one at the press.
    pub(super) fn launcher_still_friend<'a>(&'a self, account: &'a str, to: &'a str) -> impl Fn() -> bool + 'a {
        let friend = move || self.view().is_friend_of(account, to);
        let was = friend();
        move || !was || friend()
    }

    /// Social (batch 1201 D): an invite into the instance the account is in now, or an invite request, carrying `message`
    /// in one of VRChat's twelve saved messages of that kind: one that says it already, else the last VRChat lets change now
    /// (written first), else nothing is sent and the person is told how long to wait
    /// ([`orbiters_core::vrchat_api::Client::invite_saying`]). A request keeps the request's cool-down. Only with the press's account.
    /// An invite or an invite request, with `message` in a saved message, and `picture` (a file on this computer) when one
    /// was chosen: made ready by [`super::super::invite_picture::prepare`] and sent in the same request to VRChat (VRChat Plus).
    /// The account's home world set, for a flow of the person's that says so.
    pub(in crate::controller) fn launcher_home_world(&self, world: &str, account: &str) -> Result<(), String> {
        let session = self.launcher_sender(Some(account)).map_err(said)?;
        send_as(&session.client, account, |c| c.set_home_world(world)).map_err(said)
    }

    /// The invite, or the request, `id` answered with `message`: in one of the account's saved answers, as an invite's message goes
    /// ([`Self::launcher_invite_with`]).
    pub(in crate::controller) fn launcher_answer(&self, id: &str, request: bool, message: &str, account: &str) -> Result<(), String> {
        let session = self.launcher_sender(Some(account)).map_err(said)?;
        let text = orbiters_core::social::message(message);
        send_as(&session.client, account, |c| c.answer_saying(id, request, &text)).map_err(said)
    }

    pub(super) fn launcher_invite_with(&self, to: &str, invite: bool, message: Option<&str>, picture: Option<&std::path::Path>, account: Option<&str>) -> Notice {
        let kind = if invite { SentKind::Invite } else { SentKind::RequestInvite };
        let failed = |text: String| Notice::Failed { to: to.into(), action: kind, text };
        let (session, account) = match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => (session, account),
            (Err(Notice::Error(text)), _) => return failed(text),
            (Err(notice), _) => return notice,
            (Ok(_), None) => return failed(tr("This list is of another VRChat account now: nothing was sent.").into()),
        };
        let location = if invite {
            match super::super::social::own_instance(&self.view()) {
                Some(location) => Some(location),
                None => return failed(tr("You're in no instance VRChat can invite to now: join one, then invite.").into()),
            }
        } else {
            None
        };
        let message = message.map(orbiters_core::social::message).filter(|m| !m.is_empty());
        // A picture needs VRChat Plus (said before anything is read or sent), then is made ready here: what fails says
        // nothing reached VRChat.
        let png = match picture {
            None => None,
            // (While the account's own answer is still to come, VRChat says it: it refuses the picture.)
            Some(_) if !self.view().me_of(account).map_or_else(|| self.view().friends_coming.is_some(), |me| me.look.supporter) => {
                return failed(tr("Sending a picture with an invite needs VRChat Plus. Nothing was sent.").into());
            }
            Some(path) => match super::super::invite_picture::prepare(path) {
                Ok(png) => Some(png),
                Err(problem) => return failed(tr!("Nothing was sent: {why}", why = super::super::invite_picture::problem_text(problem))),
            },
        };
        let at = now();
        if !invite {
            if let Err(until) = self.launcher.locked().cooldowns.take(false, to, at) {
                return Notice::CoolingDown { to: to.into(), until };
            }
        }
        let release = |me: &Self| {
            if !invite {
                me.launcher.locked().cooldowns.release(false, to);
            }
        };
        let still = self.launcher_still_friend(account, to);
        let sent = sent_if(&session.client, account, &still, |c| match (&location, &message, png.clone()) {
            (Some(location), Some(text), png) => c.invite_saying(to, location, text, png),
            (Some(location), None, Some(png)) => c.invite_with_photo(to, location, None, png),
            (Some(location), None, None) => c.invite(to, location, None),
            (None, Some(text), png) => c.request_invite_with(to, text, png),
            (None, None, Some(png)) => c.request_invite_with_photo(to, None, png),
            (None, None, None) => c.request_invite(to),
        });
        let sent = match sent {
            Ok(()) => Ok(()),
            Err(Unsent::Failed(e)) => Err(e),
            Err(Unsent::Dropped) => {
                release(self);
                return failed(tr("Not in your friends list").into());
            }
            Err(Unsent::Changed) => {
                release(self);
                return failed(tr("This list is of another VRChat account now: nothing was sent.").into());
            }
        };
        match sent {
            Ok(()) => {
                let text = message.unwrap_or_default();
                // The copy sent, kept beside the conversations for its bubble.
                let photo = png.as_deref().and_then(|png| super::super::invite_picture::keep(&super::super::invite_picture::kept_dir(account), png)).map(|p| p.to_string_lossy().to_string());
                let entry = if invite {
                    let world = self.view().vrchat.world.world_name.clone().unwrap_or_default();
                    orbiters_core::social::Kind::Invite { world, location: location.unwrap_or_default(), message: text, photo }
                } else {
                    orbiters_core::social::Kind::Request { message: text, photo }
                };
                self.social_sent(account, to, entry);
                if !invite {
                    let cooldowns = self.launcher.locked().cooldowns.clone();
                    self.publish_launcher(&session.by, |l| cooldowns.mark(&mut l.friends, now()));
                    self.change_coming(&session.by, |coming| cooldowns.mark(&mut coming.friends, now()));
                }
                Notice::Sent { to: to.into(), action: kind }
            }
            Err(e) => {
                if !matches!(e, Error::OutcomeUnknown) {
                    release(self);
                }
                // With a picture, whether it reached VRChat: it goes in the same request, so a refusal means it did not.
                match (&png, &e) {
                    (None, _) | (_, Error::MessagesWait(_)) => failed(error_text(&e)),
                    (Some(_), Error::OutcomeUnknown) => failed(tr("VRChat may have received it with the picture: look in VRChat before sending it again.").into()),
                    // VRChat answers a photo invite it will not take with a 403: no VRChat Plus (any more), or no longer friends.
                    (Some(_), Error::NotFound) => failed(tr("VRChat refused the picture: it takes one only from VRChat Plus, and only between friends. Nothing was sent.").into()),
                    (Some(_), e) => failed(tr!("Not sent, and the picture did not reach VRChat: {why}", why = error_text(e))),
                }
            }
        }
    }

    /// Opens the profile of `id`, of the list on show; with the `name` they were met with, of anyone (the signed-in account's
    /// own reads, never a copy's).
    pub(super) fn launcher_profile(&self, id: &str, name: Option<&str>, account: Option<&str>) {
        // The row, the source it came from and this request, taken together under the launcher's lock: a press made on
        // another account's list opens nothing, and a later request (or account) makes this one write nothing.
        // The client and whose session it is are read first (never a client's lock under the launcher's).
        let session = self.launcher_client();
        let client_account = session.as_ref().map(|s| s.by.user.clone());
        let (friend, (unseen, stranger), epoch, request, session) = {
            let mut rt = self.launcher.locked();
            let view = self.view();
            let shown = view.friends_account();
            if shown != account {
                return;
            }
            // A signed-in list's profile opens only while its account is still signed in: nothing of the row (its note)
            // is shown from a list whose session ended (REQUEST15 third pass, blocker 2).
            if shown.is_some() && client_account.as_deref() != account {
                return;
            }
            // Of the signed-in account alone (as they came in just now, where its list is still being read); with none, of the copy.
            let listed = match account {
                Some(account) => view.friend_of(account, id).or_else(|| view.me_of(account).filter(|m| m.id == id)),
                None => view.launcher.friend(id).or_else(|| view.launcher.me.as_ref().filter(|m| m.id == id)),
            }
            .cloned();
            // (A friend nobody here can name yet: opened by the name they were met with, and read like a stranger.)
            let unseen = listed.is_none();
            let stranger = unseen && !account.is_some_and(|account| view.is_friend_of(account, id));
            let met = || name.filter(|_| account.is_some() && orbiters_core::vrchat_accounts::is_user_id(id)).map(|name| orbiters_core::launcher::Friend { id: id.into(), name: name.into(), ..Default::default() });
            let Some(friend) = listed.or_else(met) else { return };
            let session = session.filter(|_| client_account.as_deref() == account);
            rt.profile_request += 1;
            let request = rt.profile_request;
            let mut open = Profile { friend: friend.clone(), loading: session.is_some(), stranger, ..Profile::default() };
            // Stream V round 2: VRCX's / VRCNext's copy keeps their bio, links and pronouns (one row read; none in tests).
            if let (None, Source::Database { app, account, .. }, false) = (&session, &view.launcher.source, cfg!(test)) {
                if let Some((bio, links, pronouns)) = orbiters_core::launcher_local::profile_of(*app, account, id) {
                    (open.bio, open.links, open.pronouns) = (bio, links, pronouns);
                }
            }
            match &session {
                Some(session) => self.publish_launcher(&session.by, |l| l.profile = Some(open)),
                None => self.publish_local_list(|l| l.profile = Some(open)),
            };
            (friend, (unseen, stranger), rt.epoch, request, session)
        };
        let Some(Session { client, by }) = session else { return };
        let kept = self.launcher.locked().profiles.get(id).filter(|(at, ..)| at.elapsed() < PROFILE_FOR).map(|(_, p, u, m)| (p.clone(), u.clone(), *m));
        let (public, user, mutuals) = match kept {
            Some(kept) => kept,
            None => {
                // Each call only while this profile is still the one open (clicking down a list asks for the last one).
                let wanted = || {
                    let rt = self.launcher.locked();
                    rt.epoch == epoch && rt.profile_request == request && self.view().launcher.profile.as_ref().is_some_and(|p| p.friend.id == id)
                };
                if !wanted() {
                    return;
                }
                let public = client.detached("launcher_profile", |_| Ok(()), |c| c.public_profile(id)).unwrap_or(serde_json::Value::Null);
                if !wanted() {
                    return;
                }
                let user = client.detached("launcher_user", |_| Ok(()), |c| c.user_value(id)).unwrap_or(serde_json::Value::Null);
                if !wanted() {
                    return;
                }
                let mutuals = client.detached("launcher_mutuals", |_| Ok(()), |c| c.mutuals(id)).ok();
                let mut rt = self.launcher.locked();
                if rt.epoch != epoch {
                    return;
                }
                if rt.profiles.len() >= PROFILES_KEPT {
                    rt.profiles.retain(|_, (at, ..)| at.elapsed() < PROFILE_FOR);
                    if rt.profiles.len() >= PROFILES_KEPT {
                        rt.profiles.clear();
                    }
                }
                rt.profiles.insert(id.to_string(), (Instant::now(), public.clone(), user.clone(), mutuals));
                self.launcher_note_read(&mut rt, &by, id, &user);
                drop(rt);
                if let Some(bio) = [&public, &user].into_iter().find_map(|v| v.get("bio").and_then(serde_json::Value::as_str)) {
                    self.friend_bio_read(&by.user, id, bio);
                }
                (public, user, mutuals)
            }
        };
        // Of someone who is in no list, their look and platform are in their own answer.
        let friend = if unseen { launcher_feed::friend(&user, false).filter(|f| f.id == id).unwrap_or(friend) } else { friend };
        let mut profile = launcher_feed::profile(friend, &public, &user, mutuals);
        // (Not in the list, which is still being read: VRChat's own answer says whether they are a friend.)
        profile.stranger = stranger && !(self.view().friends_coming.is_some() && user.get("isFriend").and_then(serde_json::Value::as_bool) == Some(true));
        // Checked and written under the launcher's lock: an account change in between writes nothing.
        let rt = self.launcher.locked();
        if rt.epoch != epoch || rt.profile_request != request {
            return;
        }
        rt.notes.fill([&mut profile.friend], rt.through == Some(true));
        self.publish_launcher(&by, |l| {
            if let Some(p) = l.profile.as_mut().filter(|p| p.friend.id == profile.friend.id) {
                // (What the window read meanwhile stays.)
                (profile.worn, profile.groups) = (std::mem::take(&mut p.worn), std::mem::take(&mut p.groups));
                *p = profile;
            }
        });
        drop(rt);
    }

    /// Tests: the starts made so far, and the places on the way, are over.
    #[cfg(test)]
    pub(in crate::controller) fn launcher_starts_are_over_for_tests(&self) {
        *self.launcher_started.locked() = None;
        let mut rt = self.launcher.locked();
        rt.starting.clear();
        (rt.pending, rt.arriving, rt.kept) = (None, None, None);
    }

    #[cfg(test)]
    pub(in crate::controller) fn launcher_machine(&self, machine: Arc<dyn Machine>) {
        *self.launcher_machine.lock().unwrap() = machine;
    }
}

/// Why nothing was sent.
pub(super) fn said(notice: Notice) -> String {
    match notice {
        Notice::Error(text) | Notice::Failed { text, .. } => text,
        _ => tr("VRChat did not take the change. Try again in a moment.").into(),
    }
}
