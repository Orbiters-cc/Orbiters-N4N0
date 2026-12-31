use super::*;
use crate::controller::vrchat_login::Acts;
use orbiters_core::launcher::Friend;

/// How soon a list not read through the other computer is asked for again, twice as long after each try, at most
/// [`THROUGH_MOST`]; not at all while that one cannot be reached.
const THROUGH_AGAIN: Duration = Duration::from_secs(3);
const THROUGH_MOST: Duration = Duration::from_secs(60);

/// The friends' list as the signed-in computer has it, with what [`read_signed_in`] gives beside it.
#[derive(serde::Serialize, serde::Deserialize)]
struct AtHome {
    list: LauncherState,
    favourites: Vec<(String, String)>,
    worn: BTreeMap<String, Decorations>,
}

/// What reaches a person from `list`, as VRChat is used now: by a computer that `acts`, or not, or with the sign-in here (none).
fn sent_there(list: &mut LauncherState, acts: Option<Acts>) {
    (list.elsewhere, list.checking) = (false, false);
    match acts {
        None | Some(Acts::Does) => (list.possible.invites, list.possible.request_invite, list.possible.boop) = (true, true, true),
        Some(acts) => list.only_shows(acts == Acts::Unknown),
    }
}

/// [`read_signed_in`] through another of the member's computers: what that one has already, no request to VRChat at all.
/// `acts`: whether that one does what is pressed here.
fn read_through(client: &ClientLock, user: &str, acts: Acts) -> Result<(LauncherState, Vec<(String, String)>, BTreeMap<String, Decorations>), Error> {
    let bytes = client.detached("launcher_home", |_| Ok(()), Client::home)?;
    let AtHome { mut list, favourites, worn } = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)?;
    if !matches!(&list.source, Source::SignedIn { user_id, .. } if user_id == user) {
        return Err(Error::InvalidResponse);
    }
    list.boop_emojis = emojis::offered(Some(user));
    // What reaches a person is sent on that computer, unless it does that for this one ([`LauncherState::elsewhere`]).
    sent_there(&mut list, Some(acts));
    Ok((list, favourites, worn))
}

/// Which field each person's picture came from in VRChat's friends list ([`launcher_feed::ICON_FIELDS`]), for the
/// pictures' log: counts, and digests of the ids of those with none (never a name or an address).
#[derive(Default)]
pub(super) struct PictureFields {
    from: BTreeMap<&'static str, usize>,
    none: Vec<String>,
}

impl PictureFields {
    pub(super) fn count(&mut self, id: &str, v: &serde_json::Value) {
        match launcher_feed::icon_field(v) {
            Some(field) => *self.from.entry(field).or_default() += 1,
            None => self.none.push(orbiters_core::picture_log::who(Some(id))),
        }
    }

    pub(super) fn line(&self) -> String {
        let from: Vec<String> = self.from.iter().map(|(field, n)| format!("{field} {n}")).collect();
        let none: Vec<&str> = self.none.iter().take(40).map(String::as_str).collect();
        format!("friends list pictures from: {}; none {} {}", from.join(", "), self.none.len(), none.join(" ")) // i18n: not shown (a log line)
    }
}

impl Controller {
    /// The signed-in VRChat session, when the feature and the session allow it, and whose it is.
    pub(super) fn launcher_client(&self) -> Option<Session> {
        self.vrchat_session()
    }

    /// The live VRChat roster on this computer: on a Mac, Home's authenticated fresh engine player
    /// (verified against process birth by `MacMachine::roster`); on Windows/Linux, `snap.vrchat.runs`.
    pub(in crate::controller) fn launcher_roster(&self, snap: &crate::state::Snapshot) -> Vec<crate::state::VrchatRunShown> {
        let machine = self.launcher_machine_now();
        machine.roster().unwrap_or_else(|| snap.vrchat.runs.clone())
    }

    /// The client, only when the list on show is this very account's: a press on a row read for another account (the
    /// sign-in changed, its new list is still being read) never sends from the new one.
    /// `expected` is the account the press was made on ([`Action::As`]); a press that names none sends nothing.
    pub(in crate::controller) fn launcher_sender(&self, expected: Option<&str>) -> Result<Session, Notice> {
        let Some(session) = self.launcher_client() else {
            if self.view().vrchat_login.waiting {
                return Err(Notice::Error(tr("Your VRChat session waits for Orbiters to answer. Try again in a moment.").into()));
            }
            return Err(Notice::Error(tr("Sign in to VRChat in Settings to boop and ask for invites.").into()));
        };
        // (Before the first list is whole: the account whose friends are coming in. Each may be pressed once they are there.)
        match (self.view().friends_account(), expected) {
            (Some(shown), Some(expected)) if shown == session.by.user && session.by.user == expected => Ok(session),
            _ => Err(changed_account()),
        }
    }

    pub(in crate::controller) fn start_launcher(self: &Shared) {
        // On macOS, watch Obelisk's sessions folder with FSEvents so a game started by hand wakes the launcher
        // immediately instead of polling every GAME_EVERY (5 s) while idle.
        #[cfg(target_os = "macos")]
        let sessions_watched = {
            let machine = self.launcher_machine_now();
            if let Some(mac) = machine.as_mac() {
                let weak = Arc::downgrade(self);
                orbiters_core::folder_watch::watch_tree("obelisk-engine", vec![mac.library.join("Voile"), mac.tools.clone()], move || {
                    if let Some(ctl) = weak.upgrade() {
                        if let Some(mac) = ctl.launcher_machine_now().as_mac() {
                            *mac.host_options.locked() = None;
                        }
                        ctl.launcher.locked().game_checked = None;
                        ctl.rests.wake("launcher");
                    }
                });
            }
            let w = Arc::downgrade(self);
            let dir = self.launcher_machine_now().as_mac().map(|m| orbiters_core::obelisk::sessions_dir(m.library()));
            dir.is_some_and(|dir| {
                orbiters_core::folder_watch::watch("obelisk-sessions", vec![dir], move || {
                    if let Some(ctl) = w.upgrade() {
                        ctl.rests.wake("launcher");
                    }
                })
            })
        };
        #[cfg(not(target_os = "macos"))]
        let sessions_watched = false;
        // A newer release of the Mac's program (the engine's fixes come with it) is looked for at once.
        self.launcher_watch_newer_engine();
        // A VRChat account just signed in wakes it: its list is read at once, not at the next look (r21).
        self.schedule(
            super::super::scheduler::Lane::Io,
            "launcher",
            |s| {
                let login = &s.vrchat_login;
                (s.vrchat.running, s.vrchat.runs.len(), s.launcher.game.clone(), login.user.as_ref().map(|u| u.id.clone()), (login.revision, login.allowed, login.waiting, login.restoring))
            },
            move |ctl| {
                if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                    return super::super::scheduler::Step::Done;
                }
                ctl.launcher_tick();
                super::super::scheduler::Step::Wait(Some(ctl.launcher_rests(sessions_watched)))
            },
        );
    }

    /// How long until the next look: two seconds while an interface shows the list, a game runs or starts, or anything waits (a
    /// place to deliver, an accepted invite, a name or a picture to ask for); else until the list is read again, looked at now
    /// and then while signed in (the connection to VRChat may have come back), and at its own pace where the game is not seen in
    /// the process list (a Mac).
    pub(super) fn launcher_rests(&self, sessions_watched: bool) -> Duration {
        const TURN: Duration = Duration::from_secs(2);
        const AT_REST: Duration = Duration::from_secs(30);
        let view = self.view();
        let game = view.vrchat.running || !view.vrchat.runs.is_empty() || matches!(view.launcher.game, Game::Starting(_) | Game::Running(_));
        let rt = self.launcher.locked();
        let waits = !rt.starting.is_empty() || !rt.accepted.is_empty() || !rt.hiding.is_empty() || rt.pending.is_some() || rt.kept.is_some() || rt.play_when_ready.is_some() || rt.repairing.is_some();
        let asks = rt.pipeline.is_some() && (!rt.wanted_worlds(&view.launcher).is_empty() || !rt.wanted_pictures().is_empty());
        let (signed_in, by_hand) = (view.vrchat_login.user.is_some() || view.vrchat_login.waiting, self.launcher_machine_now().by_hand());
        if game || waits || asks || view.vrchat.remote || self.shown() {
            return TURN;
        }
        let read = match rt.retry_at {
            Some(at) => at.saturating_duration_since(Instant::now()),
            None => super::super::rest::until(rt.loaded_at, if signed_in { FULL_EVERY } else { LOCAL_EVERY }),
        };
        let poll_game = by_hand && !sessions_watched;
        read.min(if poll_game { GAME_EVERY } else if signed_in { AT_REST } else { LOCAL_EVERY }).max(TURN)
    }

    /// One look: is the source still the one read, is a read due, is the game running; then what the page says of how the
    /// list follows VRChat. A look long after the last one (the computer slept) opens the pipeline again and reads the list.
    pub(in crate::controller) fn launcher_tick(self: &Shared) {
        let woke = {
            let rt = self.launcher.locked();
            rt.following.looked.filter(|(at, wall)| slept(at.elapsed(), now() - wall)).map(|(_, wall)| wall)
        };
        self.flows_clock(woke);
        let woke = woke.is_some();
        if woke {
            log_info!("friends list: a look after a sleep: the pipeline opened again and the list read in full"); // i18n: not shown (a log line)
            self.features_woke();
        }
        self.service_accounts_tick();
        self.kept_at_launch();
        self.launcher_look(woke);
        // The first look since the service started: Home's list is now what it is to show (the window's first frame waits for it).
        if !self.view().launcher_looked {
            self.update_if(|s| !std::mem::replace(&mut s.launcher_looked, true));
        }
        self.launcher_follow();
        self.launcher.locked().following.looked = Some((Instant::now(), now()));
    }

    pub(super) fn launcher_look(self: &Shared, woke: bool) {
        // The VRChat session waits for Orbiters (the environment or account just changed, Orbiters out of reach): the list
        // on show stays as it is, neither cleared nor replaced by the local copy, and nothing is read until it is back (r20).
        let session = self.launcher_client();
        let told = self.view().vrchat_login.user.as_ref().map(|u| u.id.clone());
        // Signed in, but the window is not told yet (the sign-in's own look comes first): its list would be nobody's.
        let untold = session.as_ref().is_some_and(|s| told.as_deref() != Some(s.by.user.as_str()));
        // A saved session being restored, the account's list last on show shown meanwhile (REQUEST28): it stays too.
        let restoring = session.is_none() && {
            let view = self.view();
            view.vrchat_login.restoring && view.launcher.kept.is_some()
        };
        if self.view().vrchat_login.waiting || untold || restoring {
            let (machine, check_game) = {
                let mut rt = self.launcher.locked();
                let check_game = rt.game_checked.is_none_or(|t| t.elapsed() > GAME_EVERY);
                if check_game {
                    rt.game_checked = Some(Instant::now());
                }
                (self.launcher_machine_now(), check_game)
            };
            if check_game {
                self.launcher_game(machine.as_ref());
            }
            return;
        }
        let account = session.as_ref().map(|s| s.by.user.clone());
        let by = session.as_ref().map(|s| s.by.clone());
        let client = session.map(|s| s.client);
        // What was kept of this account, when it is there for the first time in this run (or again after another).
        let seed = by.as_ref().filter(|by| {
            let rt = self.launcher.locked();
            rt.loaded_for.as_ref() != Some(&Some(by.user.clone())) || rt.loaded_by.as_ref().is_none_or(|b| !b.same(&by.stamp))
        }).and_then(|by| self.kept_seed(by));
        let mut kept_list = None;
        let reopen;
        let source_changed;
        let mut dropped = false;
        let mut forgotten = false;
        let following = account.as_deref().is_some_and(|u| self.vrchat_following(u));
        let through = client.as_ref().is_some_and(|c| c.locked().goes_through());
        // The computer it goes through cannot be reached: nothing is tried until it can (this is woken then).
        let away = through && self.vrchat_through_held().is_none_or(|(_, _, live)| !live);
        let moved;
        let (due, machine, check_game) = {
            let mut rt = self.launcher.locked();
            // Another account of VRChat's, or the same one for another Orbiters member (or at another time of theirs).
            let another = matches!((&rt.loaded_by, &by), (Some(a), Some(b)) if !a.same(&b.stamp));
            let changed = rt.loaded_for.as_ref() != Some(&account) || another;
            // The same account signed in again (a new grant, a new client): its old connection stops, a new one opens.
            let regranted = !changed && rt.pipeline.is_some() && !matches!((&rt.pipeline_client, &client), (Some(a), Some(b)) if Arc::ptr_eq(a, b));
            // After a sleep the connection may be dead without knowing it yet (nothing told it): a new one opens at once.
            if changed || regranted || woke {
                if let Some(stop) = rt.pipeline.take() {
                    stop.store(true, Ordering::Release);
                    rt.messages_end();
                }
                rt.pipeline_client = None;
                rt.pipeline_by = None;
            }
            // Its live updates come back with a new grant, also once they stopped on the old one's revocation (r20).
            let stopped = !changed && rt.pipeline.is_none() && rt.loaded_at.is_some() && account.is_some();
            reopen = (regranted || stopped) && client.is_some();
            if changed {
                rt.pictures.clear();
                rt.worn.clear();
            }
            if changed || regranted {
                rt.epoch += 1;
            }
            source_changed = changed && rt.loaded_for.is_some();
            if changed {
                rt.failures = 0;
                rt.retry_at = None;
                rt.following = Following { looked: rt.following.looked, ..Following::default() };
                // What one account was shown (or refused) is not another's: its caches, its accepted invites, its
                // destination waiting for a Mac's game.
                rt.worlds.clear();
                rt.lookup_failed.clear();
                rt.profiles.clear();
                Self::launcher_forget_people(&mut rt);
                rt.accepted.clear();
                dropped = rt.pending.take().is_some();
                forgotten = rt.kept.take().is_some() || dropped;
                // A cool-down taken by one account's press says nothing of another's.
                rt.cooldowns = Cooldowns::default();
                rt.old_worlds.clear();
                rt.notes = Default::default();
                // Its own from before: names and pictures stay while its list is read again.
                if let Some(seed) = seed {
                    rt.worlds.extend(seed.worlds.into_iter().map(|(id, w)| (id, Some(w))));
                    rt.old_worlds.extend(seed.old_worlds);
                    rt.pictures.extend(seed.decorations.into_iter().map(|(id, p)| (id, Some(p))));
                    rt.notes = notes::Notes::from_kept(seed.list.as_ref());
                    kept_list = seed.list;
                    let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
                    if let Some(list) = kept_list.as_mut() {
                        list.boops.retain(|b| !dismissed.has_boop(b));
                    }
                }
            }
            // Through another computer now, or no longer, as the same account.
            moved = account.is_some() && rt.through.replace(through).is_some_and(|before| before != through) && !changed;
            // The pages of a read that was cut are gone on from by the same session alone; what VRChat said during a sleep is missing.
            if changed || moved {
                rt.reading = None;
            }
            if let Some(r) = rt.reading.as_mut().filter(|_| woke) {
                r.missed = true;
            }
            // While the live updates are down, the list is read in full more often (they are tried again meanwhile).
            let live_down = rt.following.pipeline_down.is_some_and(|t| t.elapsed() > LIVE_GRACE);
            let every = match account {
                Some(_) if live_down && through => Duration::from_secs(60),
                Some(_) if live_down => FULL_WHILE_DOWN,
                // The event host does the periodic reads; this device reads again when the host says it missed messages.
                Some(_) if following => FOLLOWER_FULL_EVERY,
                Some(_) => FULL_EVERY,
                None => LOCAL_EVERY,
            };
            // The pipeline came back: a full read, but not more often than every few minutes (kept pending meanwhile).
            // Through another computer the list is what that one has already: no request, so at once.
            let resync = rt.resync.load(Ordering::Acquire) && (through || rt.loaded_at.is_none_or(|t| t.elapsed() > RESYNC_AFTER));
            // Woken from a sleep: read now, unless VRChat itself asked to wait.
            // Stream V: no sign-in, and VRCX or VRCNext wrote since their copy was read (one look at their files' times).
            let wrote = account.is_none() && rt.retry_at.is_none() && rt.loaded_at.is_some_and(|t| t.elapsed() > LOCAL_SOON) && local_stamp() != rt.local_stamp;
            let due = changed
                || (moved && !rt.following.rate_limited)
                || wrote
                || (woke && account.is_some() && !rt.following.rate_limited)
                || match rt.retry_at {
                    // After a failure only its own clock counts.
                    Some(at) => Instant::now() >= at,
                    None => resync || rt.loaded_at.is_none_or(|t| t.elapsed() > every),
                };
            if due && away {
                rt.loaded_for = Some(account.clone());
                rt.loaded_by = by.as_ref().map(|b| b.stamp.clone());
                rt.failures = 0;
                rt.retry_at = Some(Instant::now());
            }
            let due = due && !away;
            if due {
                rt.resync.store(false, Ordering::Release);
            }
            let check_game = rt.game_checked.is_none_or(|t| t.elapsed() > GAME_EVERY);
            if check_game {
                rt.game_checked = Some(Instant::now());
            }
            (due, self.launcher_machine_now(), check_game)
        };
        if source_changed || moved {
            self.forget_coming();
        }
        if forgotten {
            self.joining_goes(None);
        }
        if dropped {
            self.launcher_say(changed_account());
        }
        if check_game {
            self.launcher_game(machine.as_ref());
        }
        if let (true, Some(client), Some(by)) = (reopen, &client, &by) {
            self.launcher_pipeline(client.clone(), by.clone());
        }
        // Another source: the previous account's list (friends, invites, notes, the open profile) is not shown to it,
        // not even while its own list is read or failing to be read.
        if source_changed {
            if !self.blank_launcher(|l| matches!(&l.source, Source::SignedIn { user_id, .. } if Some(user_id) != account.as_ref())) {
                self.forget_launcher(|l| l.profile = None);
            }
        }
        if let (true, false, Some(by)) = (moved, through, &by) {
            self.publish_launcher(by, |l| {
                if l.elsewhere {
                    sent_there(l, None);
                }
            });
        }
        // Its list as it was last on show, until it is read again (REQUEST28).
        if let (Some(mut list), Some(by)) = (kept_list, &by) {
            // What may be done from it is said by how VRChat is used now, not by how it was when the list was written.
            let acts = through.then(|| self.vrchat_through_acts().unwrap_or_default());
            if acts.is_some() {
                sent_there(&mut list, acts);
            }
            self.publish_launcher(by, |l| {
                let shown = matches!(&l.source, Source::SignedIn { user_id, .. } if *user_id == by.user);
                if !shown {
                    *l = list;
                } else if l.kept.is_some() {
                    (l.possible, l.elsewhere, l.checking) = (list.possible, list.elsewhere, list.checking);
                }
            });
            if self.vrchat_through_acts().is_some_and(|now| through && Some(now) != acts) {
                self.launcher_reads_again();
            }
        }
        if due {
            if self.view().launcher.friends.is_empty() {
                self.forget_launcher(|l| l.loading = true);
            }
            match (&client, &by) {
                (Some(client), Some(by)) => self.launcher_read_signed_in(client, by),
                _ => self.launcher_read_local(),
            }
        }
        if self.quitting.load(Ordering::Relaxed) {
            return;
        }
        self.launcher_settle_accepted(client.as_ref(), by.as_ref());
        if let (Some(client), Some(by)) = (&client, &by) {
            self.launcher_resolve_pictures(client, by);
            self.launcher_resolve_worlds(client, by);
            self.launcher_notes(client, by);
        }
    }

    /// The names and pictures of the worlds friends are in (VRChat's friend list names the instance only): two a look,
    /// each kept for the session (the client keeps worlds a day too).
    pub(super) fn launcher_resolve_worlds(&self, client: &Arc<ClientLock>, by: &By) {
        let wanted: Vec<String> = {
            let rt = self.launcher.locked();
            let mut ids = rt.wanted_worlds(&self.view().launcher);
            ids.truncate(2);
            ids
        };
        let mut found = Vec::new();
        let mut failed = Vec::new();
        for id in wanted {
            match client.detached("launcher_world", |_| Ok(()), |c| c.world(&id)) {
                Ok(w) => found.push((id, Some((w.name, if w.thumbnail_image_url.is_empty() { w.image_url } else { w.thumbnail_image_url })))),
                // Not shown to this account (private, deleted): asked no more.
                Err(Error::NotFound) => found.push((id, None)),
                Err(Error::RateLimited(_)) => break,
                // Passing (a time-out, VRChat unreachable): again later, not never.
                Err(_) => failed.push(id),
            }
        }
        let mut renamed = HashMap::new();
        let worlds = {
            let mut rt = self.launcher.locked();
            for (id, w) in &found {
                if rt.old_worlds.remove(id) && w.is_some() && rt.worlds.get(id) != Some(w) {
                    renamed.insert(id.clone(), w.clone());
                }
            }
            rt.worlds.extend(found);
            for id in failed {
                rt.lookup_failed.insert(id, Instant::now());
            }
            // Nothing known to write in (every unnamed world still unknown or not given): no copy, no publish. A world
            // already known is still written into a friend who just moved there.
            if renamed.is_empty() && !unnamed_worlds(&self.view().launcher).iter().any(|id| matches!(rt.worlds.get(id), Some(Some(_)))) {
                return;
            }
            rt.worlds.clone()
        };
        self.publish_launcher(by, |state| {
            if !renamed.is_empty() {
                rename_worlds(state, &renamed);
            }
            fill_worlds(state, &worlds)
        });
    }

    pub(super) fn launcher_game(self: &Shared, machine: &dyn Machine) {
        let view = self.view();
        // A Mac runs its own VRChat through Obelisk whatever it follows on the network; where Obelisk is not, a Mac
        // that follows a VRChat elsewhere is not told to get it.
        let remote = view.vrchat.remote;
        let here = if machine.by_hand() { !(remote && machine.engine_missing()) } else { orbiters_core::osc::VRCHAT_RUNS_HERE && !remote };
        // The watchers list every VRChat every 3 s already: the processes are looked at here only when they see one, or
        // while a start is under way (a Mac's game is looked for by its own scan).
        // The claims as they are before this look at the processes: only these may be ended by what it sees.
        let observed: Vec<u64> = self.launcher.locked().starting.iter().map(|c| c.id).collect();
        let claimed = !observed.is_empty();
        let look = here && (machine.by_hand() || !view.vrchat.runs.is_empty() || view.vrchat.running || claimed || matches!(view.launcher.game, Game::Starting(_) | Game::Running(_)));
        let roster = machine.roster().unwrap_or_else(|| view.vrchat.runs.clone());
        let runs = if look { runs_with_profiles(machine, &roster) } else { Vec::new() };
        let claims = self.launcher_retire_claims(&observed, &runs);
        {
            let mut rt = self.launcher.locked();
            let unknown: Vec<u32> = runs.iter().filter(|r| r.2.is_none()).map(|r| r.0).collect();
            rt.unknown_since.retain(|pid, _| unknown.contains(pid));
            for pid in unknown {
                rt.unknown_since.entry(pid).or_insert_with(Instant::now);
            }
        }
        // The accounts seen on each profile are remembered, so the choice says whose each one is.
        let learned: Vec<(u32, String)> = roster
            .iter()
            // Only a profile its log confirmed: until then the roster's 0 means "not known".
            .filter(|r| r.profile_known)
            .filter_map(|r| r.account.clone().filter(|a| !a.is_empty()).map(|a| (r.profile, a)))
            .filter(|(p, a)| view.settings.launch.profiles.get(p) != Some(a) && *p <= orbiters_core::vrchat_launch::PROFILE_MAX)
            .collect();
        if !learned.is_empty() {
            self.update_settings(|s| s.launch.profiles.extend(learned));
        }
        let running: Vec<(u32, bool)> = runs.iter().map(|r| (r.0, r.1)).collect();
        let trouble = if here { machine.start_trouble() } else { None };
        let picture_lost = if here { machine.picture_lost() } else { None };
        let desktop_game = if here { machine.desktop_game(&running.iter().map(|(pid, _)| *pid).collect::<Vec<_>>()) } else { None };
        // A Mac has no native process watcher to publish the roster. Home has already checked
        // the launcher birth and read that launch's own log. Publish only the person's live game.
        #[cfg(target_os = "macos")]
        if machine.by_hand() {
            let mine: Vec<_> = roster.iter().filter(|r| Some(r.pid) == desktop_game && r.driver == crate::state::VrchatDriverShown::Person).cloned().collect();
            self.update_if(|s| {
                if s.vrchat.runs == mine {
                    return false;
                }
                s.vrchat.runs = mine;
                true
            });
        }
        machine.set_mouse_and_camera(view.settings.orbit.mac_mouse_and_camera);
        let (camera, home_features) = if here { machine.camera(desktop_game) } else { (false, None) };
        orbiters_core::here::engine_gives_camera(camera);
        // (Not asked anew beside a game that runs.)
        let mac = machine.as_mac().filter(|_| here);
        // Not said yet: the switch is only there on a Mac whose engine did say it.
        let vr_can = mac.map_or(VrOffered::default(), |mac| running.is_empty().then(|| mac.vr_offered()).flatten().unwrap_or_else(|| {
            let vr = &view.launcher.vr;
            VrOffered { plays: vr.offered || view.settings.launch.mac_vr, wifi: vr.knows_wifi, quality: vr.knows_quality, panel: vr.knows_panel, overlay: vr.knows_overlay || super::super::headset_memory::left() }
        }));
        orbiters_core::here::engine_shows_overlay(vr_can.overlay);
        let repairing = self.launcher.locked().repairing;
        let engine_trouble = if here { machine.engine_problem() } else { None }.map(|p| orbiters_core::launcher::EngineTrouble { paths: p.paths, action: p.action, repairing: repairing.is_some(), percent: repairing.flatten() });
        // A start that failed after it was asked for (the game's own start, far from the press): said, and over.
        let failed = machine.start_failure();
        if let Some(words) = &failed {
            *self.launcher_started.locked() = None;
            self.launcher_start_fails(words);
            let pending = self.launcher.locked().pending.take();
            if let Some(pending) = pending.filter(|pending| pending.proof && !words.is_empty()) {
                self.launcher_join_failed(pending.errand, JoinFailure::Gone);
            }
        }
        // (No words: the person gave it up.)
        if let Some(words) = failed.as_ref().filter(|words| !words.is_empty()) {
            let notice = Notice::Error(tr!("VRChat could not be started: {reason}", reason = words));
            let asked = self.vrchat_now();
            self.launcher_notice(asked.as_ref(), notice.clone());
            let ctl = self.clone();
            std::thread::Builder::new().name("launcher-start-failed".into()).spawn(move || {
                std::thread::sleep(NOTICE_FOR);
                ctl.launcher_notice_over(asked.as_ref(), &notice);
            }).or_log("a thread could not be started");
        }
        let vr_stops = mac.map(MacMachine::vr_stops).unwrap_or_default();
        let vr_run = mac.and_then(|mac| mac.play().newest()).filter(|launch| launch.vr && !launch.over && failed.is_none());
        let vr_waits = mac.is_some_and(|mac| mac.play().vr_waits());
        let game = match running.first() {
            Some((_, desktop)) => Game::Running(if *desktop { LaunchMode::Desktop } else { LaunchMode::Vr }),
            None if !here => Game::NotRunning,
            None => match view.launcher.game {
                // Still starting for as long as the machine says so (the engine may download first).
                Game::Starting(mode) if failed.is_none() && machine.starting() => Game::Starting(mode),
                // A start just asked for is "starting" until VRChat shows up (or a minute passes).
                Game::Starting(mode) if failed.is_none() && self.launcher_started_recently() => Game::Starting(mode),
                _ if machine.engine_missing() => Game::NoEngine,
                _ if !machine.installed() => Game::NotInstalled,
                _ => Game::NotRunning,
            },
        };
        // The last VRChat went: Easy Anti-Cheat is unloading its driver from now (`anticheat`).
        if running.is_empty() && matches!(view.launcher.game, Game::Running(_)) {
            self.launcher.locked().eac.ended = Some(Instant::now());
        }
        // The start asked for on a Mac came up: quit soon after (to play on another profile), it is not one still under way.
        // (Held by a press being decided right now, it is looked at again at the next look.)
        if matches!(game, Game::Running(_)) && machine.direct() {
            if let Some(mut started) = self.launcher_started.try_locked() {
                *started = None;
            }
        }
        // A Mac's one start is followed by its machine, not by the claims of the starts beside one another.
        let starting = match game {
            Game::Starting(mode) if machine.by_hand() => vec![(machine.newest_profile().unwrap_or(0), mode)],
            _ => claims,
        };
        // Where the game is started by hand in another app, no profile can be given to it.
        let profiles = if here && (!machine.by_hand() || machine.direct()) { game_profiles(&self.view().settings.launch.profiles, &runs, &roster, &starting) } else { Vec::new() };
        let several = self.launcher_several(machine, None);
        if here {
            self.launcher_look_for_logs(machine, &runs, &roster, several);
            self.launcher_go_pending(machine, &runs, &roster);
        }
        let log_trouble = self.launcher.locked().log_trouble.clone();
        // VRChat is in Obelisk now, and Play was asked for before it was: played at once (Obelisk comes to the front).
        let waited = match game {
            Game::NoEngine | Game::NotInstalled => None,
            _ => self.launcher.locked().play_when_ready.take(),
        };
        if let Some(since) = waited {
            // Used once, whole, whatever comes of it.
            let queued = self.launcher.locked().queued.take();
            let fresh = |at: &Instant| at.elapsed() < PLAY_WHEN_READY_FOR;
            if machine.by_hand() && matches!(game, Game::NotRunning) && fresh(&since) {
                let errand = match queued {
                    Some((errand, at)) if fresh(&at) => errand,
                    old => Errand::plain(old.as_ref().map_or(LaunchMode::Desktop, |(errand, _)| errand.mode), old.and_then(|(errand, _)| errand.profile)),
                };
                let ctl = self.clone();
                std::thread::Builder::new().name("launcher-queued".into()).spawn(move || {
                    let notice = ctl.launcher_run(errand);
                    ctl.launcher_say(notice);
                }).or_log("a thread could not be started");
            } else if let Some((errand, _)) = queued.filter(|(errand, _)| errand.destination.is_some()) {
                // Its game did not come, or another is there: said, and nothing is started for it.
                self.launcher_join_failed(errand, JoinFailure::Elsewhere);
            }
        }
        self.publish_people();
        // Published only when something changed (this runs every few seconds).
        let mut ended = false;
        self.publish_machine(|m| {
            let unresolved = runs.iter().filter(|r| r.2.is_none()).count() as u32;
            // A set-up that ended (VRChat is there to play) is no longer on show.
            if matches!(m.engine_setup, Some(EngineSetup::Checking | EngineSetup::Game { .. })) && !matches!(game, Game::NotInstalled | Game::NoEngine) {
                m.engine_setup = None;
            }
            m.several_profiles = several;
            m.log_trouble = log_trouble;
            m.picture_lost = picture_lost;
            m.desktop_game = desktop_game;
            m.camera = camera;
            m.home_features = home_features;
            (m.vr.offered, m.vr.knows_wifi, m.vr.knows_quality) = (vr_can.plays, vr_can.wifi, vr_can.quality);
            (m.vr.knows_panel, m.vr.knows_overlay) = (vr_can.panel, vr_can.overlay);
            (m.vr.refused, m.vr.stopped) = vr_stops;
            m.vr.run_link = vr_run.as_ref().map(|launch| launch.vr_link).unwrap_or_default();
            m.vr.run = vr_run.and_then(|launch| launch.vr_run);
            if m.vr.run.is_some() {
                m.vr.engine_new = None;
            }
            m.vr.waits = vr_waits;
            m.engine_trouble = engine_trouble;
            m.unresolved = unresolved;
            m.start_trouble = trouble;
            if matches!(game, Game::Running(_)) {
                m.start_held = None;
            }
            m.profiles = profiles;
            ended = crate::vr_start::session_ended(&m.game, &game);
            m.game = game;
            m.play = here;
        });
        // VRChat ended: the programs started with it that close with it, as they are set now, are closed (batch 1216).
        if ended {
            crate::vr_start::vrchat_ended(&self.view().settings.vr_start.tools);
        }
    }

    pub(super) fn launcher_started_recently(&self) -> bool {
        // A game the person starts by hand in Obelisk takes its sign-in, an update check and Easy Anti-Cheat first.
        let patience = if self.launcher_machine_now().by_hand() { MAC_STARTING_FOR } else { STARTING_FOR };
        self.launcher_started.locked().is_some_and(|t| t.elapsed() < patience)
    }

    /// Whether the logs of the VRChats that run are read, and why not where they have had the time (with one VRChat profile
    /// nothing goes by a log, and none is looked for).
    pub(super) fn launcher_look_for_logs(&self, machine: &dyn Machine, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown], several: bool) {
        if !several {
            let mut rt = self.launcher.locked();
            rt.unlogged.clear();
            rt.log_trouble = None;
            return;
        }
        let unread: Vec<u32> = runs.iter().map(|run| run.0).filter(|pid| !roster.iter().any(|r| r.pid == *pid && r.logged)).collect();
        let late = {
            let mut rt = self.launcher.locked();
            rt.unlogged.retain(|pid, _| unread.contains(pid));
            for pid in &unread {
                rt.unlogged.entry(*pid).or_insert_with(Instant::now);
            }
            runs.len() == unread.len() && rt.unlogged.values().any(|since| since.elapsed() > LOG_WITHIN)
        };
        // Said of the games that run: with the last one it was said of, it is over.
        let trouble = late.then(|| machine.log_problem()).flatten();
        self.launcher.locked().log_trouble = trouble;
    }


    pub(super) fn launcher_read_local(&self) {
        // What they had written before this read: a write during it is read again next time.
        self.launcher.locked().local_stamp = local_stamp();
        // (Tests never look at the person's own VRCX or VRCNext.)
        let read = if cfg!(test) { Ok(orbiters_core::launcher_local::nothing()) } else { orbiters_core::launcher_local::read_now() };
        let Ok(mut state) = read else {
            // Caught while VRCX / VRCNext write their copy: the list on show stays if it is a local copy; again in a few
            // seconds. A list read with a VRChat sign-in that is over goes at once (its private details with it).
            {
                let mut rt = self.launcher.locked();
                rt.loaded_for = Some(None);
                rt.retry_at = Some(Instant::now() + LOCAL_RETRY);
            }
            if self.blank_launcher(|l| matches!(l.source, Source::SignedIn { .. })) {
                self.forget_launcher(|l| l.loading = false);
            }
            return;
        };
        let groups: Vec<(String, String)> = state.groups.iter().filter(|g| g.kind == orbiters_core::launcher::GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
        {
            let mut rt = self.launcher.locked();
            // What was put away here stays away (the copy's files still list it).
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            keep_away(&mut state, dismissed, true);
            rt.loaded_for = Some(None);
            rt.loaded_at = Some(Instant::now());
            rt.retry_at = None;
            rt.favourite_groups = groups;
        }
        self.publish_local_list(|shown| {
            // The account's own profile is read on its own (`launcher_mine`): kept for the same account only.
            if shown.source == state.source {
                state.mine = shown.mine.clone();
            }
            // An open profile stays only when the source is the same copy (never from a VRChat sign-in into a local one).
            let same_source = matches!((&shown.source, &state.source), (Source::Database { app: a, .. }, Source::Database { app: b, .. }) if a == b);
            state.profile = shown.profile.clone().filter(|p| same_source && state.friends.iter().any(|f| f.id == p.friend.id));
            state.notice = shown.notice.clone();
            *shown = state;
        });
    }

    /// The friend `id` of `user`'s as they are known here: on the list on show when it is that account's, else by the name their
    /// conversation keeps.
    pub(super) fn launcher_knows(&self, user: &str, id: &str) -> Option<Friend> {
        let view = self.view();
        let theirs = matches!(&view.launcher.source, Source::SignedIn { user_id, .. } if user_id == user);
        view.launcher.friend(id).filter(|_| theirs).cloned().or_else(|| {
            let name = self.social_name(user, id)?;
            Some(Friend { id: id.to_string(), name, ..Friend::default() })
        })
    }

    pub(super) fn launcher_read_signed_in(self: &Shared, client: &Arc<ClientLock>, by: &By) {
        let began = Instant::now();
        let through = client.locked().goes_through();
        let says = || self.view().vrchat_login.through.as_ref().map(|t| t.acts).unwrap_or_default();
        let acts = says();
        let read = if through {
            read_through(client, &by.user, acts)
        } else {
            // (None: the sign-in changed, said below.)
            let Some(read) = self.launcher_read_pages(client, by) else { return };
            read
        };
        // The sign-in (or the Orbiters member) changed while the pages were read: this read belongs to no one shown; the
        // next look starts again.
        if !self.launcher_client().is_some_and(|s| s.by.user == by.user && s.by.stamp.same(&by.stamp)) {
            self.launcher.locked().reading = None;
            return;
        }
        // The same account another way by now (a sign-in here, another computer): that way's own read says it.
        if !self.vrchat_login.locked().is_way(client, through) {
            self.launcher.locked().reading = None;
            self.forget_coming();
            return self.launcher_reads_again();
        }
        let account = Some(by.user.clone());
        match read {
            Ok((mut state, groups, worn)) => {
                let pipeline = {
                    let mut rt = self.launcher.locked();
                    rt.loaded_for = Some(account);
                    rt.loaded_by = Some(by.stamp.clone());
                    rt.loaded_at = Some(Instant::now());
                    rt.failures = 0;
                    rt.retry_at = None;
                    rt.following.live_at = Some(now());
                    rt.following.failed = None;
                    (rt.following.rate_limited, rt.following.put_off) = (false, false);
                    // What the pipeline missed while it was down is in this read; but not what one it opened itself missed since: that
                    // one would have been opened now, and what it misses is read again then.
                    let missed = rt.reading.as_ref().is_some_and(|r| r.opened && r.missed);
                    rt.resync.store(missed, Ordering::Release);
                    rt.favourite_groups = groups;
                    rt.worn = worn;
                    rt.cooldowns.mark(&mut state.friends, now());
                    // Accepted here and on the way: VRChat still lists them until the account arrives.
                    state.invites.retain(|i| !rt.accepted.iter().any(|a| a.invite.id == i.id));
                    let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
                    keep_away(&mut state, dismissed, false);
                    for f in &mut state.friends {
                        if let Some(d) = rt.worn.get(&f.id) {
                            apply_pictures(&rt.pictures, d, &mut f.look);
                        }
                    }
                    // The worlds named already keep their names: a full read does not blank them for a moment.
                    fill_worlds(&mut state, &rt.worlds);
                    // (Refused during this read: the next look asks again, as ever.)
                    rt.pipeline.is_none() && !rt.reading.as_ref().is_some_and(|r| r.refused)
                };
                let written = self.launcher_commit_read_of(by, Some((client, through)), state);
                self.launcher_read_ends(by, written);
                // It said so, or could not be reached any more, while this was read; or VRChat is used another way since.
                if !written || (through && says() != acts) {
                    self.launcher_reads_again();
                }
                if pipeline {
                    self.launcher_pipeline(client.clone(), by.clone());
                }
            }
            Err(e) => {
                let put_off = matches!(e, Error::RateLimited(_)) || (e == Error::Unavailable && client.locked().unwell_since(began));
                let first = {
                    // Tried for this account: the next try after a growing wait, never every two seconds.
                    let mut rt = self.launcher.locked();
                    rt.loaded_for = Some(account);
                    rt.loaded_by = Some(by.stamp.clone());
                    rt.failures += 1;
                    // Through another computer: asked again soon, it costs VRChat nothing, and is no error to say (what is known
                    // stays; whether that computer can be reached is said by itself).
                    rt.retry_at = Some(Instant::now() + if through { THROUGH_AGAIN.saturating_mul(1 << (rt.failures - 1).min(5)).min(THROUGH_MOST) } else { retry_wait(rt.failures, &e, orbiters_core::pipeline::random()) });
                    rt.following.failed = (!through).then(|| error_text(&e));
                    rt.following.rate_limited = matches!(e, Error::RateLimited(_));
                    rt.following.put_off = put_off;
                    rt.failures == 1
                };
                if through && !first {
                    return;
                }
                if through {
                    log_info!("friends list: not read through the other device yet ({class})", class = orbiters_core::app_log::Word(e.class())); // i18n: not shown (a log line)
                    return;
                }
                let text = error_text(&e);
                // Said once per run of failures (an expired session, VRChat unreachable), not at every try again.
                if self.launcher.locked().failures == 1 && self.vrchat_now().is_some_and(|n| n.same(&by.stamp)) {
                    self.notify(super::super::NoticeKind::Error, text.clone());
                }
                if self.vrchat_now().is_some_and(|n| n.same(&by.stamp)) {
                    self.forget_launcher(|l| l.loading = false);
                }
                self.publish_notice(Some(&by.stamp), |_| Some(Some(Notice::Error(text))));
            }
        }
    }

    /// Tests: a full read's list, however it was read.
    #[cfg(test)]
    pub(in crate::controller) fn launcher_commit_read(self: &Shared, by: &By, state: LauncherState) {
        self.launcher_commit_read_of(by, None, state);
    }

    /// A full read's list into the state: published only when it differs from what is on show, and only while VRChat is used
    /// the way it was read (`way`). Whether it was that account's and that way's.
    pub(in crate::controller) fn launcher_commit_read_of(self: &Shared, by: &By, way: Option<(&Arc<ClientLock>, bool)>, mut state: LauncherState) -> bool {
        #[cfg(test)]
        self.test_point("commit");
        // Its friends were coming in over nobody's list (or another tool's copy): what was opened from them is this account's.
        let coming = self.view().friends_coming.as_ref().is_some_and(|c| c.user_id == by.user);
        // The notes, which no page of friends carries. (Held until the list is on show: one written now is not lost under it.)
        let rt = self.launcher.locked();
        rt.notes.fill(&mut state.friends, way.is_some_and(|(_, through)| through));
        self.publish_launcher_of(by, way, |shown| {
            // The own profile, card lists and all, stays for the same account (it is read on its own, `launcher_mine`): a
            // scheduled read never erases them.
            let same_account = shown.source == state.source || (coming && !matches!(shown.source, Source::SignedIn { .. }));
            if same_account {
                state.mine = shown.mine.clone();
            }
            // An open profile stays only when the list on show was this same account's, and the person is in it.
            if same_account {
                state.leaving = shown.leaving.clone();
            }
            // (Someone who is no friend is in no list: their window stays.)
            state.profile = shown.profile.clone().filter(|p| same_account && (p.stranger || state.is_friend(&p.friend.id) || state.me.as_ref().is_some_and(|m| m.id == p.friend.id)));
            // Opened while their page was still to come: a friend after all.
            let friend_after_all = state.profile.as_ref().is_some_and(|p| p.stranger && state.is_friend(&p.friend.id));
            if let Some(p) = state.profile.as_mut().filter(|_| friend_after_all) {
                p.stranger = false;
            }
            state.notice = shown.notice.clone();
            state.loading = false;
            *shown = state;
        })
    }

    /// The list as it is here now, for another of the member's computers with no sign-in (batch 1239): of the account `user`,
    /// read in this run and followed since; none otherwise. Nothing of what this computer alone says goes with it.
    pub(in crate::controller) fn launcher_home(&self, user: &str) -> Option<Vec<u8>> {
        let (favourites, worn) = {
            let rt = self.launcher.locked();
            if rt.loaded_at.is_none() || rt.loaded_for.as_ref()?.as_deref() != Some(user) {
                return None;
            }
            (rt.favourite_groups.clone(), rt.worn.clone())
        };
        let view = self.view();
        let l = &view.launcher;
        if l.kept.is_some() || !matches!(&l.source, Source::SignedIn { user_id, .. } if user_id == user) {
            return None;
        }
        let list = LauncherState {
            source: l.source.clone(),
            possible: l.possible.clone(),
            me: l.me.clone(),
            friends: l.friends.clone(),
            unnamed: l.unnamed.clone(),
            groups: l.groups.clone(),
            invites: l.invites.clone(),
            boops: l.boops.clone(),
            group_announcements: l.group_announcements.clone(),
            ..LauncherState::default()
        };
        serde_json::to_vec(&AtHome { list, favourites, worn }).ok()
    }

    /// The worlds' names and pictures, and the decorations', known in this run ([`super::super::vrchat_kept`] keeps them).
    pub(in crate::controller) fn launcher_lookups(&self) -> (HashMap<String, (String, String)>, HashMap<String, String>) {
        let rt = self.launcher.locked();
        let worlds = rt.worlds.iter().filter(|(id, _)| !rt.old_worlds.contains(*id)).filter_map(|(id, w)| Some((id.clone(), w.clone()?))).collect();
        (worlds, rt.pictures.iter().filter_map(|(id, p)| Some((id.clone(), p.clone()?))).collect())
    }

    /// The one pipeline connection, until the account changes (or the session ends).
    pub(super) fn launcher_pipeline(self: &Shared, client: Arc<ClientLock>, by: By) {
        let stop = Arc::new(AtomicBool::new(false));
        let waiting = Arc::new(orbiters_core::pipeline::Waiting::default());
        let user = by.user.clone();
        {
            let mut rt = self.launcher.locked();
            rt.pipeline = Some(stop.clone());
            rt.pipeline_waiting = waiting.clone();
            rt.pipeline_client = Some(client.clone());
            rt.pipeline_by = Some(by);
            // Down until it says it is up (since the drop, when it dropped before).
            rt.messages_end();
        }
        // Another of the member's devices holds this account's events (sync 1130 S): its messages come over the direct link,
        // through this very stand-in, and no websocket is opened here.
        if self.vrchat_follows(&user, &stop) {
            return;
        }
        // With no session here there is nothing to open one with: the holder's messages come once it is followed (batch 1239).
        if client.locked().goes_through() {
            return;
        }
        // Tests never open a websocket to VRChat.
        if cfg!(test) {
            return;
        }
        let weak = Arc::downgrade(self);
        let mine = stop.clone();
        let host_user = user.clone();
        let spawned = std::thread::Builder::new().name("vrchat-pipeline".into()).spawn(move || {
            let ended = orbiters_core::pipeline::run(
                &stop,
                &waiting,
                || pipeline_token(&client),
                |message| {
                    // A message of an account (or a sign-in) that is no longer the one shown is not applied.
                    if let Some(ctl) = weak.upgrade() {
                        ctl.launcher_message_of(&stop, message);
                        // The member's other devices that follow this one's events get it too (sync 1130 S).
                        if !stop.load(Ordering::Acquire) {
                            ctl.vrchat_forward(&host_user, message);
                        }
                    }
                },
                |up| {
                    if let Some(ctl) = weak.upgrade() {
                        ctl.launcher_pipeline_says(&stop, up);
                    }
                },
            );
            if ended == orbiters_core::pipeline::Ended::Refused {
                if let Some(ctl) = weak.upgrade() {
                    ctl.launcher_pipeline_refused(&stop);
                }
            }
        });
        if spawned.is_err() {
            let mut rt = self.launcher.locked();
            if rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, &mine)) {
                rt.pipeline = None;
                rt.pipeline_client = None;
            }
        }
    }

    /// VRChat refused the connection `from` for good: the next look opens another, not the read that is under way.
    pub(in crate::controller) fn launcher_pipeline_refused(&self, from: &Arc<AtomicBool>) {
        let mut rt = self.launcher.locked();
        if rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, from)) {
            rt.pipeline = None;
            rt.pipeline_client = None;
            rt.messages_end();
            if let Some(r) = rt.reading.as_mut() {
                r.refused = true;
            }
        }
    }

    /// The pipeline `from` is up, or down (only while it is still the launcher's). Up after it was down a while: what came
    /// meanwhile was missed, so the list is read in full (at once after failed reads: VRChat is reachable again, unless it
    /// asked to wait or is out of service). The same path the pipeline's thread takes; tests call it for a made-up connection.
    pub(in crate::controller) fn launcher_pipeline_says(&self, from: &Arc<AtomicBool>, up: bool) -> bool {
        let mut rt = self.launcher.locked();
        if !rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, from)) || from.load(Ordering::Acquire) {
            return false;
        }
        let was_down = rt.following.pipeline_down.map(|t| t.elapsed());
        // Whose events these are (each event says its account: S11).
        let whose = rt.pipeline_by.as_ref().map(|b| b.user.clone()).unwrap_or_default();
        if !up {
            rt.messages_end();
            drop(rt);
            self.vrchat_forward_up(&whose, false, false);
            return true;
        }
        rt.messages_begin();
        rt.following.live_at = Some(now());
        if was_down.is_some_and(|d| d > MISSED_AFTER) {
            rt.resync.store(true, Ordering::Release);
        }
        let read_now = rt.failures > 0 && !rt.following.put_off;
        if read_now {
            rt.retry_at = Some(Instant::now());
        }
        drop(rt);
        // Followers of this device's events hear it too, and read again what it missed (sync 1130 S).
        self.vrchat_forward_up(&whose, up, was_down.is_some_and(|d| d > MISSED_AFTER));
        if read_now || was_down.is_some_and(|d| d > MISSED_AFTER) {
            self.rests.wake("launcher");
        }
        true
    }

    /// Tests: the pipeline the next look would open for the session there is (sync 1130 S: the event host's stand-in when
    /// this device follows one).
    #[cfg(test)]
    pub(in crate::controller) fn launcher_open_pipeline_for_tests(self: &Shared) {
        let session = self.vrchat_session().expect("signed in to VRChat");
        self.launcher_pipeline(session.client, session.by);
    }

    /// Tests: the list is due at the next look; how many reads in a row failed before.
    #[cfg(test)]
    pub(in crate::controller) fn launcher_due_for_tests(&self) -> u32 {
        let mut rt = self.launcher.locked();
        rt.loaded_at = None;
        rt.failures
    }

    /// How VRChat is used has changed, or what the computer it is used through does: the list is read again. What that one does
    /// not do left the list already (`vrchat_login::Runtime::hold_to_way`); what it does now is offered once read.
    pub(in crate::controller) fn launcher_reads_again(&self) {
        self.launcher.locked().resync.store(true, Ordering::Release);
        self.rests.wake("launcher"); // i18n: not shown (a worker's name)
    }

    /// The event host's pipeline missed messages (sync 1130 S): this device, following it, reads the list again.
    /// Whether the live pipeline took it (sync 1130 S, round 6: a follower acknowledges a batch only once taken).
    pub(in crate::controller) fn launcher_resync_from_host(&self, from: &Arc<AtomicBool>) -> bool {
        let mut rt = self.launcher.locked();
        if !rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, from)) || from.load(Ordering::Acquire) {
            return false;
        }
        rt.resync.store(true, Ordering::Release);
        if let Some(r) = rt.reading.as_mut() {
            r.missed = true;
        }
        drop(rt);
        self.rests.wake("launcher");
        true
    }

    /// Who holds this account's events changed (sync 1130 S): the pipeline there is stops, and the next look opens the right
    /// one (this device's own, or the host's stand-in).
    pub(in crate::controller) fn launcher_events_moved(&self) {
        {
            let mut rt = self.launcher.locked();
            if let Some(stop) = rt.pipeline.take() {
                stop.store(true, Ordering::Release);
                rt.messages_end();
            }
            rt.pipeline_client = None;
            rt.pipeline_by = None;
        }
        self.rests.wake("launcher");
    }

    /// What the page says of how the list follows VRChat: nothing while it does; else why not and since when.
    pub(super) fn launcher_follow(&self) {
        let view = self.view();
        let user = match &view.launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        let signed_in = user.is_some();
        let login = &view.vrchat_login;
        let session = self.vrchat_session().is_some();
        // The sign-in's own lock, never under the launcher's.
        let orbiters = login.waiting && self.vrchat_orbiters_unanswered();
        let vrchat_unanswered = !session && login.restoring && self.vrchat_restore_unanswered();
        let grounds = {
            let mut rt = self.launcher.locked();
            if rt.following.pipeline_up {
                rt.following.live_at = Some(now());
            }
            Grounds {
                waiting: login.waiting || (!session && login.restoring),
                orbiters,
                vrchat_unanswered,
                // Read in this run, for this very account (not the list kept from before).
                read: rt.loaded_at.is_some() && rt.loaded_for.as_ref() == Some(&user) && view.launcher.kept.is_none(),
                failed: rt.following.failed.clone(),
                away: login.through.as_ref().filter(|t| !t.live).map(|t| t.name.clone()),
                pipeline_up: rt.following.pipeline_up,
                down_for: rt.following.pipeline_down.map(|t| t.elapsed()),
            }
        };
        let behind = signed_in.then(|| behind_why(&grounds)).flatten().map(|why| {
            let since = view.launcher.kept.or(self.launcher.locked().following.live_at);
            Behind { since, why }
        });
        {
            let mut rt = self.launcher.locked();
            if rt.following.told != behind {
                let why = match behind.as_ref().map(|b| &b.why) {
                    None => "following VRChat",                         // i18n: not shown (a log line)
                    Some(BehindWhy::Connecting) => "connecting",        // i18n: not shown (a log line)
                    Some(BehindWhy::Orbiters) => "waiting for Orbiters", // i18n: not shown (a log line)
                    Some(BehindWhy::Vrchat(_)) => "VRChat not answering", // i18n: not shown (a log line)
                    Some(BehindWhy::Away(_)) => "the device VRChat is used through is away", // i18n: not shown (a log line)
                    Some(BehindWhy::Live) => "live updates down",       // i18n: not shown (a log line)
                };
                log_info!("friends list: {why}", why = why); // i18n: not shown (a log line)
                rt.following.told = behind.clone();
            }
        }
        if view.launcher.behind != behind {
            self.forget_launcher(|l| l.behind = behind.filter(|_| matches!(l.source, Source::SignedIn { .. })));
        }
    }

    /// One message of the pipeline `from`: applied only while it is still the launcher's pipeline (an old connection
    /// of an account, or of a sign-in, that was replaced never writes into the list on show).
    /// Whether the live pipeline took it (sync 1130 S, round 6: a follower acknowledges a batch only once taken).
    pub(in crate::controller) fn launcher_message_of(&self, from: &Arc<AtomicBool>, message: &str) -> bool {
        self.launcher_apply(Some(from), message)
    }

    /// One pipeline message applied to the list.
    #[cfg(test)]
    pub(in crate::controller) fn launcher_message(&self, message: &str) {
        let _ = self.launcher_apply(None, message);
    }

    /// Applies `message`; with `from`, only while that is still the launcher's pipeline. The check and the write happen
    /// under the launcher's lock held throughout, so a pipeline replaced meanwhile (another account, a new sign-in)
    /// cannot write into the new list between the two.
    pub(super) fn launcher_apply(&self, from: Option<&Arc<AtomicBool>>, message: &str) -> bool {
        let mut rt = self.launcher.locked();
        if let Some(from) = from {
            if !rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, from)) || from.load(Ordering::Acquire) {
                return false;
            }
        }
        // Whose connection it came on.
        let by = match (from, &rt.pipeline_by) {
            (Some(_), Some(by)) => by.clone(),
            // Tests hand a message in for the session there is.
            (None, _) => match self.vrchat_session() {
                Some(session) => session.by,
                None => return false,
            },
            _ => return false,
        };
        // A clear or hide from VRChat (another device) also ends an accepted invite waiting here: its card never comes
        // back. Seen by applying the message to the accepted ones alone.
        if !rt.accepted.is_empty() {
            let mut probe = LauncherState { invites: rt.accepted.iter().map(|a| a.invite.clone()).collect(), ..LauncherState::default() };
            launcher_feed::apply(&mut probe, &[], message, now());
            let left: Vec<String> = probe.invites.iter().map(|i| i.id.clone()).collect();
            rt.accepted.retain(|a| left.contains(&a.invite.id));
        }
        // A list being read takes it in too; where none is whole yet, that is all of it.
        if self.launcher_reading_hears(&mut rt, &by, message) {
            return true;
        }
        self.launcher_apply_to_list(&mut rt, &by, message);
        true
    }

    /// `message` onto the list on show, of `by`'s account, with the launcher's lock held.
    pub(super) fn launcher_apply_to_list(&self, rt: &mut Runtime, by: &By, message: &str) {
        // (Only onto an account's list: a word about one friend makes no list of nobody's.)
        if !matches!(self.view().launcher.source, Source::SignedIn { .. }) {
            return;
        }
        let dismissed = rt.dismissed.get_or_insert_with(load_dismissed).clone();
        let accepted: Vec<String> = rt.accepted.iter().map(|a| a.invite.id.clone()).chain(rt.hiding.iter().cloned()).collect();
        let groups = rt.favourite_groups.clone();
        let mut applied = None;
        self.publish_launcher(by, |state| {
            let a = launcher_feed::apply(state, &groups, message, now());
            state.boops.retain(|b| !dismissed.has_boop(b));
            // An invite accepted here and on the way does not come back with a repeated notification.
            state.invites.retain(|i| !accepted.contains(&i.id));
            applied = Some(a);
        });
        for (id, d) in applied.unwrap_or_default().decorations {
            rt.worn.insert(id, d);
        }
        // Someone moved to a world to name, or wears what has no picture yet.
        if !unnamed_worlds(&self.view().launcher).is_empty() || !rt.wanted_pictures().is_empty() {
            self.rests.wake("launcher");
        }
    }

    /// Decorations' pictures, a few per look (each one a call, paced), then written into the friends that wear them.
    pub(super) fn launcher_resolve_pictures(&self, client: &Arc<ClientLock>, by: &By) {
        let wanted: Vec<String> = {
            let mut ids = self.launcher.locked().wanted_pictures();
            ids.truncate(3);
            ids
        };
        if wanted.is_empty() {
            return;
        }
        let mut found = Vec::new();
        let mut failed = Vec::new();
        for id in wanted {
            match client.detached("launcher_picture", |_| Ok(()), |c| c.inventory_template_picture(&id)) {
                Ok(p) => found.push((id, Some(p))),
                Err(Error::NotFound | Error::InvalidResponse) => found.push((id, None)),
                Err(Error::RateLimited(_)) => break,
                Err(_) => failed.push(id),
            }
        }
        let (pictures, worn) = {
            let mut rt = self.launcher.locked();
            rt.pictures.extend(found);
            for id in failed {
                rt.lookup_failed.insert(id, Instant::now());
            }
            (rt.pictures.clone(), rt.worn.clone())
        };
        self.publish_launcher(by, |state| {
            for f in &mut state.friends {
                if let Some(d) = worn.get(&f.id) {
                    apply_pictures(&pictures, d, &mut f.look);
                }
            }
        });
    }

}
