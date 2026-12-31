use super::*;
use orbiters_core::app_log::Word;
use orbiters_core::log_info;
use orbiters_core::vrchat_api::through::carry;

/// A mode's name in the log.
fn mode_word(mode: LaunchMode) -> &'static str {
    // i18n: not shown (the log)
    match mode {
        LaunchMode::Vr => "VR",
        LaunchMode::Desktop => "desktop",
    }
}

impl Controller {
    /// The destination that waits for a VRChat coming up: delivered once that one is up (as an invite to oneself, which VRChat
    /// shows once the person is in), or, for a private one where there are several profiles, once that very VRChat's own log
    /// proves its account; else Home says why not, and it is kept.
    pub(super) fn launcher_go_pending(self: &Shared, machine: &dyn Machine, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown]) {
        self.launcher_arrivals(runs, roster);
        let newest = machine.newest_launch();
        let starting = machine.starting();
        let (waited, pending) = {
            let mut rt = self.launcher.locked();
            let trouble = rt.log_trouble.clone().filter(|_| rt.unlogged.values().any(|since| since.elapsed() > LOG_WITHIN));
            let Some(pending) = rt.pending.as_mut() else { return };
            let waited = pending.look(newest, runs, roster, starting, trouble.as_ref());
            let pending = pending.clone();
            if !matches!(waited, Waited::Wait(_)) {
                rt.pending = None;
            }
            (waited, pending)
        };
        // The VRChat it was proven for, or that came up for it: no other one takes it.
        let Pending { errand, proof, seen, .. } = pending;
        match waited {
            Waited::Wait(step) if proof => self.joining_goes(Some(step)),
            Waited::Wait(_) | Waited::Over => {}
            Waited::Failed(why) => self.launcher_join_failed(errand, why),
            Waited::Deliver => {
                let ctl = self.clone();
                let asked = self.vrchat_now();
                std::thread::Builder::new().name("launcher-pending".into()).spawn(move || {
                    // To the account it was asked for only (the pending one is dropped at an account change, and checked here).
                    let notice = ctl.launcher_deliver(&errand, seen.map(|(pid, _)| pid));
                    match &notice {
                        Notice::Error(words) if proof => ctl.launcher_join_failed(errand, JoinFailure::NotSent(words.clone())),
                        // Followed by its own log until it is there ([`Arriving`]), where it went by the link.
                        _ if proof && ctl.launcher_shows_arriving(&errand) => ctl.joining_goes(Some(JoinStep::Arriving)),
                        _ if proof => ctl.joining_goes(None),
                        _ => {}
                    }
                    ctl.launcher_notice(asked.as_ref(), notice.clone());
                    std::thread::sleep(NOTICE_FOR);
                    ctl.launcher_notice_over(asked.as_ref(), &notice);
                }).or_log("a thread could not be started");
            }
        }
    }

    /// VRChat was started without the private place of `errand`: it waits for that VRChat to prove its account. `before`: the
    /// VRChats that ran before that start.
    pub(super) fn launcher_join_after(&self, machine: &dyn Machine, errand: Errand, before: Vec<u32>) {
        let world = errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
        let by = errand.by();
        {
            let mut rt = self.launcher.locked();
            let profile = errand.profile.or(Some(0));
            rt.kept = None;
            rt.pending = Some(Pending { errand: Errand { profile, ..errand }, since: Instant::now(), proof: true, before, launch: machine.newest_launch().map(|(id, _)| id), seen: None });
        }
        // (Nothing to say to anyone else signed in by now, nor of the place before.)
        if !by.is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::Starting })) {
            self.joining_goes(None);
        }
    }

    /// A place that was not delivered: Home says why, it is kept, and the card of the invite it is of comes back.
    pub(super) fn launcher_join_failed(&self, errand: Errand, why: JoinFailure) {
        let world = errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
        let by = errand.by();
        {
            let mut rt = self.launcher.locked();
            if let Some(accepted) = errand.invite.as_ref().and_then(|id| rt.accepted.iter_mut().find(|a| a.invite.id == *id)) {
                // (Given back as one that never got there: at the next look.)
                accepted.at = Instant::now().checked_sub(ARRIVE_WITHIN + Duration::from_secs(1)).unwrap_or(accepted.at);
            }
            rt.kept = Some(errand);
        }
        // (Nothing to say to anyone else signed in by now.)
        if !by.is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::Failed(why) })) {
            self.joining_goes(None);
        }
    }

    /// Whether the game that runs on this Mac is positively another account's than `account` (each one's own log says so), where
    /// there are several profiles: the account's own invite to itself would reach no game here.
    pub(in crate::controller) fn launcher_game_is_anothers(&self, machine: &dyn Machine, account: Option<&str>) -> bool {
        let Some(account) = account.filter(|_| machine.by_hand() && self.launcher_several(machine, None)) else { return false };
        let roster = machine.roster_now().unwrap_or_default();
        let runs = machine.running();
        let anothers = |pid: u32| roster.iter().any(|r| r.pid == pid && r.account_id.as_deref().is_some_and(|id| id != account));
        !runs.is_empty() && runs.iter().all(|run| anothers(run.0))
    }

    /// The place of `errand` does not go to the game that runs, which is another account's: said, and kept for another try.
    pub(super) fn launcher_not_this_game(&self, errand: Errand) -> Notice {
        // (One that waited for that game to say whose it is has its answer too.)
        let waited = {
            let mut rt = self.launcher.locked();
            let waits = rt.pending.as_ref().is_some_and(|pending| pending.proof);
            waits.then(|| rt.pending.take()).flatten()
        };
        if let Some(waited) = waited {
            self.launcher_join_failed(waited.errand, JoinFailure::OtherAccount);
        }
        self.launcher_join_failed(errand, JoinFailure::OtherAccount);
        Notice::Error(tr("VRChat is running as another account: switch accounts there, then press Try again.").into())
    }

    /// `place` went with a start made again: what waited for it, or kept it, is over.
    pub(super) fn launcher_went_with_it(&self, place: &Place) {
        let over = {
            let mut rt = self.launcher.locked();
            let same = |errand: &Errand| errand.destination.as_ref().is_some_and(|d| (&d.world_id, &d.instance_id) == (&place.world_id, &place.instance_id));
            let waited = rt.pending.as_ref().is_some_and(|pending| pending.proof && same(&pending.errand));
            let kept = rt.kept.as_ref().is_some_and(same);
            if waited {
                rt.pending = None;
            }
            if kept {
                rt.kept = None;
            }
            waited || kept
        };
        if over {
            self.joining_goes(None);
        }
    }

    /// Go there's start for a private place that does not go with one, of the VRChat account `account`: on the default profile,
    /// the place after it.
    pub(in crate::controller) fn launcher_start_there(self: &Shared, world: &str, instance: &str, bound: bool, account: &str) -> Result<(), String> {
        let Some(place) = launcher_feed::place(&format!("{world}:{instance}"), "") else { return Err(tr("VRChat does not know this world.").into()) };
        let mode = self.view().settings.launch.mode_again();
        match self.launcher_play_on(Errand { bound, asked: self.vrchat_now(), ..Errand::plain(mode, Some(0)).to(Some(place), Some(account)) }) {
            Notice::Error(words) => Err(words),
            _ => Ok(()),
        }
    }

    /// The place kept is given up.
    pub(super) fn launcher_forget_joining(&self) {
        if self.launcher.locked().kept.take().is_some() {
            self.joining_goes(None);
        }
    }

    /// A press again for the place kept, whose VRChat is up (its profile's) or coming up: it waits for that one's proof; where it
    /// cannot be told whose that one is, the account's own invite to itself goes, which is nobody else's.
    pub(super) fn launcher_join_running(&self, machine: &dyn Machine, errand: &Errand) -> Option<Notice> {
        let view = self.view();
        let roster = machine.roster().unwrap_or_else(|| view.vrchat.runs.clone());
        let runs = runs_with_profiles(machine, &roster);
        let on = errand.profile.unwrap_or(0);
        let unproven = matches!(view.launcher.joining.as_ref().map(|j| &j.step), Some(JoinStep::Failed(why)) if why.unproven());
        if unproven && runs.iter().any(|run| run.2.is_none_or(|profile| profile == on)) {
            if self.launcher_game_is_anothers(machine, errand.account.as_deref()) {
                return Some(self.launcher_not_this_game(errand.clone()));
            }
            let notice = errand.destination.as_ref().map(|place| carry::pressed_if(errand.pressed, || self.launcher_invite_self(place, errand.account.as_deref())))?;
            if !matches!(notice, Notice::Error(_)) {
                self.launcher_forget_joining();
            }
            return Some(notice);
        }
        let run = runs.into_iter().find(|run| run.2 == Some(on))?;
        self.launcher_join_after(machine, errand.clone(), Vec::new());
        {
            let mut rt = self.launcher.locked();
            if let Some(pending) = rt.pending.as_mut() {
                // That very one, whoever started it: its own log says whose it is.
                pending.launch = None;
                pending.seen = Some((run.0, Instant::now()));
            }
        }
        self.joining_goes(Some(JoinStep::SigningIn));
        Some(Notice::Sent { to: errand.destination.as_ref().map(|p| p.world_id.clone()).unwrap_or_default(), action: SentKind::Join })
    }

    /// The place of `errand`, to the VRChat that runs: as an invite to oneself on a Mac, by its link elsewhere (or such an invite
    /// where the link cannot be given): to the process `to` alone, where one is named.
    pub(super) fn launcher_deliver(&self, errand: &Errand, to: Option<u32>) -> Notice {
        let Some(place) = &errand.destination else { return no_longer_running() };
        let machine = self.launcher_machine_now();
        if machine.by_hand() {
            return carry::pressed_if(errand.pressed, || self.launcher_invite_self(place, errand.account.as_deref()));
        }
        let travel: Arc<dyn super::super::travel::Travel> = self.travel.locked().clone().unwrap_or_else(|| Arc::new(super::super::travel::Real));
        let agents = self.launcher_agents(machine.as_ref());
        let processes = travel.running();
        let chosen = super::super::travel::route(false, &processes, &agents, |p| travel.whose(p));
        if chosen == super::super::travel::Route::Start {
            return no_longer_running();
        }
        let roster = machine.roster_now().unwrap_or_else(|| self.view().vrchat.runs.clone());
        let went = self.launcher_hand(machine.as_ref(), travel.as_ref(), chosen, &processes, &agents, errand, to, true);
        match &went {
            Ok(super::super::travel::Went::Direct) => self.launcher_follow_arrival(errand, to.or_else(|| super::super::travel::the_persons(&processes, &agents, travel.as_ref())), Vec::new(), &roster, true),
            Ok(super::super::travel::Went::Invited(super::super::travel::Detour::InGame)) => self.launcher_follow_invite(errand, to.or_else(|| super::super::travel::the_persons(&processes, &agents, travel.as_ref())), &roster),
            Ok(super::super::travel::Went::Started) => self.launcher_follow_arrival(errand, None, processes.clone(), &roster, true),
            _ => {}
        }
        self.launcher_handed(errand, went)
    }

    /// Follows the place of `errand`, handed to the VRChat `pid` (or, `None`, gone with a start made beside `before`), until its
    /// log shows it there; `show`: Home says it is on its way meanwhile.
    pub(in crate::controller) fn launcher_follow_arrival(&self, errand: &Errand, pid: Option<u32>, before: Vec<u32>, roster: &[crate::state::VrchatRunShown], show: bool) {
        if errand.destination.is_none() {
            return;
        }
        let arriving = Arriving { show, ..Arriving::new(errand.clone(), pid, before, roster) };
        self.launcher.locked().arriving = Some(arriving);
    }

    /// Whether the place of `errand`, just handed over, is followed by a log that is read: Home then says it is on its way.
    pub(super) fn launcher_shows_arriving(&self, errand: &Errand) -> bool {
        let mut rt = self.launcher.locked();
        let Some(a) = rt.arriving.as_mut().filter(|a| a.errand == *errand && a.seen.read) else { return false };
        a.shown = true;
        true
    }

    /// Go there's place (Worlds, 3D worlds, events, the assistant, the overlay), handed to the person's VRChat or gone with a
    /// start: followed as Home's are ([`Arriving`]), and said on Home when it does not arrive.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::controller) fn launcher_follow_go(&self, world: &str, instance: &str, bound: bool, account: &str, went: &super::super::travel::Went, processes: &[u32], agents: &super::super::travel::Agents, travel: &dyn super::super::travel::Travel, roster: &[crate::state::VrchatRunShown]) {
        let name = self.launcher.locked().worlds.get(world).cloned().flatten().map(|(name, _)| name).unwrap_or_default();
        let Some(place) = launcher_feed::place(&format!("{world}:{instance}"), &name) else { return };
        let errand = Errand { bound, asked: self.vrchat_now(), ..Errand::plain(self.view().settings.launch.mode_again(), Some(0)).to(Some(place), Some(account)) };
        match went {
            super::super::travel::Went::Direct => self.launcher_follow_arrival(&errand, super::super::travel::the_persons(processes, agents, travel), Vec::new(), roster, true),
            super::super::travel::Went::Started => self.launcher_follow_arrival(&errand, None, processes.to_vec(), &[], true),
            super::super::travel::Went::Invited(super::super::travel::Detour::InGame) => self.launcher_follow_invite(&errand, super::super::travel::the_persons(processes, agents, travel), roster),
            super::super::travel::Went::Invited(_) => {}
        }
    }

    /// An invite to oneself sent for `errand` into the game that runs (owner's decision, 2026-12-03): Home says it waits for him to
    /// accept it in VRChat, until its log shows him there; else, after a while, that it was not accepted, with Send it again.
    pub(super) fn launcher_follow_invite(&self, errand: &Errand, pid: Option<u32>, roster: &[crate::state::VrchatRunShown]) {
        if errand.destination.is_none() {
            return;
        }
        let mut arriving = Arriving { invited: true, ..Arriving::new(errand.clone(), pid, Vec::new(), roster) };
        let world = errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
        arriving.shown = errand.by().is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::AcceptInvite }));
        self.launcher.locked().arriving = Some(arriving);
    }

    /// The place handed over, as its VRChat's log says now: there (nothing more is said), handed again once where VRChat
    /// ignored it, or why it is not there, with Try again.
    pub(super) fn launcher_arrivals(self: &Shared, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown]) {
        let (arrival, arriving) = {
            let mut rt = self.launcher.locked();
            let Some(arriving) = rt.arriving.as_mut() else { return };
            let arrival = arriving.look(runs, roster);
            let copy = arriving.clone();
            if !matches!(arrival, Arrival::Wait | Arrival::Again(_) | Arrival::Page) {
                rt.arriving = None;
            }
            (arrival, copy)
        };
        // What each kind of instance did by each route, for the owner's test of what a running VRChat does with a link (batch 1203).
        if !matches!(arrival, Arrival::Wait) {
            let kind = arriving.errand.destination.as_ref().map(|p| format!("{:?}", p.access)).unwrap_or_default();
            let route = if arriving.started { "a start carrying the link" } else { "the link into the running game" }; // i18n: not shown (a log line)
            log_info!("launch route: {kind} instance by {route}: {arrival:?} after {secs:.0} s", kind = kind, route = route, arrival = arrival, secs = arriving.since.elapsed().as_secs_f32()); // i18n: not shown (a log line)
        }
        let joining = self.view().launcher.joining.clone();
        let on_show = joining.as_ref().is_some_and(|j| matches!(j.step, JoinStep::Arriving | JoinStep::PressJoin | JoinStep::AcceptInvite));
        match arrival {
            Arrival::Wait => {
                let read = arriving.pid.is_some_and(|pid| roster.iter().any(|r| r.pid == pid && r.travels.read));
                if arriving.show && !arriving.shown && read {
                    let world = arriving.errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
                    // "Joining…" until VRChat's log says what it did: joined, or opened the world's page (then: press Join).
                    if arriving.errand.by().is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::Arriving })) {
                        if let Some(a) = self.launcher.locked().arriving.as_mut().filter(|a| a.errand == arriving.errand) {
                            a.shown = true;
                        }
                    }
                }
            }
            Arrival::There => {
                let mut rt = self.launcher.locked();
                if rt.kept.as_ref() == Some(&arriving.errand) {
                    rt.kept = None;
                }
                drop(rt);
                if on_show {
                    self.joining_goes(None);
                }
            }
            Arrival::Unknown => {
                if on_show {
                    self.joining_goes(None);
                }
            }
            Arrival::Page => {
                let world = arriving.errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
                if arriving.errand.by().is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::PressJoin })) {
                    if let Some(a) = self.launcher.locked().arriving.as_mut().filter(|a| a.errand == arriving.errand) {
                        a.shown = true;
                    }
                }
            }
            Arrival::Failed(why) => {
                log_info!("launcher: a place handed to VRChat did not arrive: {why:?}", why = why); // i18n: not shown (a log line)
                self.launcher_join_failed(arriving.errand, why);
            }
            Arrival::Again(pid) => {
                let ctl = self.clone();
                std::thread::Builder::new().name("launcher-again".into()).spawn(move || {
                    // Once more, now that VRChat is in a world: the very game it went to, and only while it may have it. As an
                    // invite only when none was asked for before (a start carried the link): one press sends one.
                    let machine = ctl.launcher_machine_now();
                    let travel: Arc<dyn super::super::travel::Travel> = ctl.travel.locked().clone().unwrap_or_else(|| Arc::new(super::super::travel::Real));
                    let agents = ctl.launcher_agents(machine.as_ref());
                    let processes = travel.running();
                    let went = ctl.launcher_hand(machine.as_ref(), travel.as_ref(), super::super::travel::Route::Pipe, &processes, &agents, &arriving.errand, Some(pid), arriving.started);
                    if went.is_err() {
                        ctl.launcher.locked().arriving = None;
                        ctl.launcher_join_failed(arriving.errand, JoinFailure::Ignored);
                    }
                }).or_log("a thread could not be started");
            }
        }
    }

    /// The VRChats agents run, and whether this computer uses several profiles, for [`super::super::travel`].
    pub(in crate::controller) fn launcher_agents(&self, machine: &dyn Machine) -> super::super::travel::Agents {
        super::super::travel::Agents { main: self.sides.main_pid(), sides: self.sides.side_pids(), several: self.launcher_several(machine, None) }
    }

    /// The place of `errand` along the route `chosen`: how it went. Whoever takes the link is asked whose it is as it does, and
    /// whether it is the one named (`to`): never a private link of one account's to another's game. `invites`: this press has asked
    /// for no invite to oneself yet. One that failed is not asked for again, here or after (its outcome may be unknown, and a
    /// second one arrives beside the first): where the link does not go either, its failure is what is said.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn launcher_hand(&self, machine: &dyn Machine, travel: &dyn super::super::travel::Travel, chosen: super::super::travel::Route, processes: &[u32], agents: &super::super::travel::Agents, errand: &Errand, to: Option<u32>, invites: bool) -> Result<super::super::travel::Went, HandFailure> {
        let Some(place) = errand.destination.as_ref() else { return Err(HandFailure::Said(no_longer_running())) };
        let account = errand.account.as_deref();
        if errand.scoped() && !self.launcher_live(account) {
            return Err(HandFailure::Said(changed_account()));
        }
        let may = |pid: Option<u32>| (to.is_none() || pid == to) && self.launcher_may_hand(machine, pid, &place.instance_id, errand.bound, account);
        // A start is Home's Play in the errand's mode, with the default profile's Options (VRChat started beside the agents').
        let options = orbiters_core::vrchat_launch::arguments(errand.mode, &self.view().settings.launch, None);
        // Into a running VRChat a place that is not public goes as the account's own invite to itself, sent now (owner's decision,
        // 2026-12-03): he accepts it in VRChat. Where it cannot be sent, the link goes, and VRChat shows the world's page with Join.
        let mut failed = None;
        if invites && chosen == super::super::travel::Route::Pipe && super::super::travel::invite_in_game(&place.instance_id) {
            if let Some(account) = account {
                if let Ok(session) = self.launcher_sender(Some(account)) {
                    match carry::pressed_if(errand.pressed, || send_as(&session.client, account, |c| c.invite_self(&place.world_id, &place.instance_id))) {
                        Ok(()) => return Ok(super::super::travel::Went::Invited(super::super::travel::Detour::InGame)),
                        Err(notice) => {
                            log_info!("launcher: the invite to oneself could not be sent: the link goes (VRChat's page)"); // i18n: not shown (a log line)
                            failed = Some(notice);
                        }
                    }
                }
            }
        }
        // Into a running VRChat, an instance that is not public goes with its short name, read now for the account it is for.
        let short = || self.launcher_short_name(account, place);
        super::super::travel::go_on(travel, chosen, processes, agents, &place.world_id, &place.instance_id, &short, &options, &may).map_err(|failure| match (failure, failed) {
            (super::super::travel::GoFailure::Invite(_), Some(notice)) => HandFailure::Said(notice),
            (failure, _) => HandFailure::Not(failure),
        })
    }

    /// The short name of `place` for the link into a running VRChat, read with `account`'s session (an instance that is not
    /// public: VRChat's own launch links and VRCX's carry it). `None` for a public one, or when it cannot be read: the bare link
    /// goes then, as it did, and the arrival check says if VRChat does not go there.
    pub(super) fn launcher_short_name(&self, account: Option<&str>, place: &Place) -> Option<String> {
        if orbiters_core::vrchat_launch::is_public_instance(&place.instance_id) {
            return None;
        }
        let account = account?;
        let session = self.launcher_sender(Some(account)).ok()?;
        match send_as(&session.client, account, |c| c.instance_short_name(&place.world_id, &place.instance_id)) {
            Ok(short) => short,
            Err(_) => {
                log_info!("launcher: the instance's short name could not be read: the bare link goes"); // i18n: not shown (a log line)
                None
            }
        }
    }

    /// What is said of how it went; the account's own invite to itself is sent where that is the way (no start is held by then: it
    /// waits for VRChat).
    pub(super) fn launcher_handed(&self, errand: &Errand, went: Result<super::super::travel::Went, HandFailure>) -> Notice {
        use super::super::travel::{GoFailure, Went};
        let Some(place) = errand.destination.clone() else { return no_longer_running() };
        let account = errand.account.as_deref();
        match went.map_err(|failure| match failure {
            HandFailure::Said(notice) => Err(notice),
            HandFailure::Not(failure) => Ok(failure),
        }) {
            Ok(Went::Direct | Went::Started | Went::Invited(_)) => Notice::Sent { to: place.world_id, action: SentKind::Join },
            Err(Err(notice)) => notice,
            Err(Ok(failure)) => match failure {
                GoFailure::Invite(why) => match (self.launcher_sender(account), account) {
                    (Ok(session), Some(account)) => match carry::pressed_if(errand.pressed, || send_as(&session.client, account, |c| c.invite_self(&place.world_id, &place.instance_id))) {
                        Ok(()) => Notice::Sent { to: place.world_id, action: SentKind::Join },
                        Err(notice) => notice,
                    },
                    _ if self.launcher_client().is_some() => changed_account(),
                    // What its log's trouble is, where that is why.
                    _ if why == super::super::travel::Detour::Unidentified => match self.launcher_machine_now().log_problem() {
                        Some(trouble) => Notice::Error(crate::pages::launcher::destinations::log_words(&trouble)),
                        None => Notice::Error(tr("Sign in to VRChat in Settings so an invite to this instance can be sent to you.").into()),
                    },
                    _ => Notice::Error(tr("VRChat did not take the link. Sign in to VRChat in Settings so an invite can be sent instead.").into()),
                },
                GoFailure::AgentBusy => Notice::Error(tr("Only the assistant's VRChat is running. Close it first.").into()),
                GoFailure::Start(words) => Notice::Error(tr!("VRChat could not be started: {reason}", reason = words)),
                GoFailure::BadDestination => Notice::Error(tr("VRChat does not know this world.").into()),
            },
        }
    }

    /// An outcome nobody waits for, shown as an action's is.
    pub(super) fn launcher_say(self: &Shared, notice: Notice) {
        let asked = self.vrchat_now();
        self.launcher_notice(asked.as_ref(), notice.clone());
        let ctl = self.clone();
        std::thread::Builder::new().name("launcher-said".into()).spawn(move || {
            std::thread::sleep(NOTICE_FOR);
            ctl.launcher_notice_over(asked.as_ref(), &notice);
        }).or_log("a thread could not be started");
    }

    /// Whether this computer uses several VRChat profiles: one other than the default one is on Home's choice, or runs or starts now
    /// (Home's or an agent's), the one a start is about to be made on (`starting`) among them. Nothing else says so. What runs is
    /// what its command line says and what its log does: one that says the default profile takes nothing from the other.
    pub(in crate::controller) fn launcher_several(&self, machine: &dyn Machine, starting: Option<u32>) -> bool {
        let view = self.view();
        let roster = machine.roster().unwrap_or_else(|| view.vrchat.runs.clone());
        let mut now: Vec<u32> = machine.running_profiles().into_iter().filter_map(|run| run.2).chain(roster.iter().filter(|r| r.profile_known).map(|r| r.profile)).chain(starting).collect();
        {
            let rt = self.launcher.locked();
            now.extend(rt.starting.iter().filter(|claim| claim.holds()).map(|claim| claim.profile));
            now.extend(rt.pending.iter().filter_map(|pending| pending.errand.profile));
        }
        now.extend(self.sides.marks().into_iter().map(|mark| mark.profile));
        now.extend(machine.newest_profile().filter(|_| machine.starting()));
        now.extend(view.launcher.profiles.iter().filter(|p| p.starting.is_some()).map(|p| p.profile));
        orbiters_core::vrchat_launch::several(view.settings.launch.profiles.keys().copied(), now)
    }

    /// Takes `profile`, which does not run, off Home's choice: what is remembered of it goes (VRChat's own sign-in on it is
    /// VRChat's).
    pub(super) fn launcher_forget_profile(self: &Shared, profile: u32) -> Option<Notice> {
        let machine = self.launcher_machine_now();
        {
            // No start is decided meanwhile: one just decided on this profile counts, and one decided after counts without it.
            let _started = self.launcher_started.locked();
            let shown = self.view().launcher.profiles.iter().any(|p| p.profile == profile && (p.running.is_some() || p.starting.is_some()));
            let roster = machine.roster().unwrap_or_else(|| self.view().vrchat.runs.clone());
            let starts = self.launcher_claimed(profile) || (machine.starting() && machine.newest_profile() == Some(profile));
            let runs = || runs_with_profiles(machine.as_ref(), &roster).iter().any(|run| run.2 == Some(profile));
            if shown || starts || runs() {
                return Some(Notice::Error(tr("VRChat is already running.").into()));
            }
            self.update_settings(|s| drop(s.launch.profiles.remove(&profile)));
        }
        // Home's choice as it is now.
        self.launcher_game(machine.as_ref());
        None
    }

    /// How the destination of `errand` goes to a VRChat about to be started on `profile`: the one rule.
    /// Owner's rule 1 (2026-12-03): a private place goes with the start, on whatever profile is chosen. Before the start, a profile
    /// whose last sign-in (its VRChat log, remembered on Home's profile choice) is another account than the one the place is for
    /// is said, with what to do, rather than starting a game that cannot enter it. Unknown: it starts.
    pub(super) fn launcher_profile_mismatch(&self, errand: &Errand, profile: u32) -> Option<Notice> {
        if !errand.private() {
            return None;
        }
        let owner = errand.owner()?;
        let view = self.view();
        let me = view.vrchat_login.user.as_ref().filter(|u| u.id == owner)?;
        let known = view.settings.launch.profiles.get(&profile).map(|name| name.trim()).filter(|name| !name.is_empty())?;
        let mine = me.display_name.trim();
        (!mine.is_empty() && !known.eq_ignore_ascii_case(mine)).then(|| {
            Notice::Error(tr!(
                "VRChat's profile {profile} was last signed in as {other}, not {me}: this instance is {me}'s. Choose {me}'s profile, or a New · Public instance.",
                profile = profile,
                other = known,
                me = mine
            ))
        })
    }

    pub(super) fn launcher_start_way(&self, machine: &dyn Machine, errand: &Errand, profile: u32) -> Way {
        orbiters_core::vrchat_launch::way(errand.private(), errand.owner(), To::Start { several: self.launcher_several(machine, Some(profile)) })
    }

    /// The account of the VRChat that runs as process `pid`: what its own log says at this moment, its command line and its log
    /// agreeing on its profile.
    pub(super) fn launcher_account_of(&self, machine: &dyn Machine, pid: u32) -> Option<String> {
        let roster = machine.roster_now().unwrap_or_else(|| self.view().vrchat.runs.clone());
        let said = roster.iter().find(|r| r.pid == pid && r.profile_known)?;
        let (_, _, profile) = machine.running_profiles().into_iter().find(|run| run.0 == pid)?;
        said.account_id.clone().filter(|_| profile.is_none_or(|profile| profile == said.profile))
    }

    /// Whether the VRChat of process `pid` (`None`: one started on the default profile) may be handed the link of `instance`:
    /// the one rule, for a destination of the account `owner` (`bound`: whatever its instance is).
    pub(in crate::controller) fn launcher_may_hand(&self, machine: &dyn Machine, pid: Option<u32>, instance: &str, bound: bool, owner: Option<&str>) -> bool {
        use orbiters_core::vrchat_launch::{is_public_instance, way};
        let private = bound || !is_public_instance(instance);
        let several = private && self.launcher_several(machine, pid.is_none().then_some(0));
        let game = pid.filter(|_| several).and_then(|pid| self.launcher_account_of(machine, pid));
        let to = match pid {
            Some(_) => To::Running { several, proven: game.as_deref() },
            None => To::Start { several },
        };
        way(private, owner, to) == Way::Direct
    }

    /// Whether `place` is an instance made here for a VRChat account: that one's alone, whatever its kind. `Err`: made for
    /// another than the one `account` pressed it as, where there are several profiles.
    /// (`starting`: the profile chosen for the start.)
    pub(super) fn launcher_made(&self, place: &Place, account: Option<&str>, starting: Option<u32>) -> Result<bool, Notice> {
        match self.made_for(&place.world_id, &place.instance_id) {
            None => Ok(false),
            Some(owner) if account == Some(owner.as_str()) => Ok(true),
            Some(_) if self.launcher_several(self.launcher_machine_now().as_ref(), starting) => Err(made_for_another()),
            Some(_) => Ok(false),
        }
    }

    pub(super) fn launcher_invite_self(&self, place: &Place, account: Option<&str>) -> Notice {
        // Only for the account the press was made on, while its list is on show (AN-2).
        match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => match send_as(&session.client, account, |c| c.invite_self(&place.world_id, &place.instance_id)) {
                Ok(()) => Notice::Sent { to: place.world_id.clone(), action: SentKind::Join },
                Err(notice) => notice,
            },
            _ if self.launcher_client().is_some() => changed_account(),
            _ => Notice::Error(tr("Sign in to VRChat in Settings so an invite to this instance can be sent to you.").into()),
        }
    }


    /// Accepts the invite `invite` of the list of `account` and plays it as `errand` says (its mode, its profile). One accept per
    /// invite, reserved before anything starts; the card goes at once and VRChat hides the invite once the account got there
    /// ([`Self::launcher_settle_accepted`]).
    pub(super) fn launcher_accept(self: &Shared, invite: &str, errand: Errand, account: Option<&str>, stamp: Option<super::super::devices::DevicesStamp>) -> Notice {
        // Stream V round 2: an invite VRCX or VRCNext recorded, with no session here: VRChat's own link to its instance (no
        // session needed), and put away here (VRChat's copy of it is hidden by whoever has a session).
        if let Some(owner) = account.filter(|a| self.vrchat_signed_in_now().is_none() && self.launcher_copy_of(a)) {
            let found = self.view().launcher.invites.iter().find(|i| i.id == invite).cloned();
            let Some(found) = found.filter(|i| i.place.is_some()) else { return Notice::Error(tr("This invite is no longer here.").into()) };
            let notice = self.launcher_run(Errand { bound: true, ..errand.to(found.place.clone(), Some(owner)) });
            if !matches!(notice, Notice::Error(_)) {
                self.launcher_dismiss(invite, Some(owner), stamp);
            }
            return notice;
        }
        // An invite is the account's whose list showed it: never accepted for another, nor with no sign-in.
        let owner = match (self.launcher_sender(account), account) {
            (Ok(_), Some(owner)) => owner.to_string(),
            (sender, _) => return notice_or_changed(sender.err()),
        };
        let found = self.view().launcher.invites.iter().find(|i| i.id == invite).cloned();
        let Some(found) = found.filter(|i| i.place.is_some()) else { return Notice::Error(tr("This invite is no longer here.").into()) };
        // One accept per invite: reserved before anything starts (two presses, two threads).
        {
            let from = match &self.view().launcher.me {
                Some(me) => match &me.whereabouts {
                    Whereabouts::World(p) => Some((p.world_id.clone(), p.instance_id.clone())),
                    _ => None,
                },
                None => None,
            };
            let mut rt = self.launcher.locked();
            if rt.accepted.iter().any(|a| a.invite.id == invite) {
                return Notice::Error(tr("This invite is no longer here.").into());
            }
            rt.accepted.push(Accepted { invite: found.clone(), at: Instant::now(), owner: owner.clone(), from, hide_failures: 0, hide_again: None, moved: false, pressed: errand.pressed });
        }
        let notice = self.launcher_run(Errand { bound: true, invite: Some(invite.to_string()), ..errand.to(found.place.clone(), Some(&owner)) });
        if matches!(notice, Notice::Error(_)) {
            // Not on the way: the reservation goes, the card stays.
            self.launcher.locked().accepted.retain(|a| a.invite.id != invite);
        } else {
            // The card goes here at once; VRChat hides the invite only once the account got there (a start that
            // fails, or lands at home, leaves it in VRChat and brings the card back).
            self.forget_launcher(|l| l.invites.retain(|i| i.id != invite));
        }
        notice
    }

    /// One press, done: on the profile it names, or as Play does.
    pub(super) fn launcher_run(self: &Shared, mut errand: Errand) -> Notice {
        if (errand.private() || errand.scoped()) && errand.asked.is_none() {
            errand.asked = self.vrchat_now();
        }
        if errand.again {
            let machine = self.launcher_machine_now();
            if errand.scoped() && !self.launcher_live(errand.account.as_deref()) {
                return changed_account();
            }
            if let Some(notice) = self.launcher_join_running(machine.as_ref(), &errand) {
                return notice;
            }
        }
        let machine = self.launcher_machine_now();
        if let Some(notice) = self.anticheat_first(&machine, &errand) {
            return notice;
        }
        let (waiting, claims) = {
            let rt = self.launcher.locked();
            (rt.pending.as_ref().map(|pending| pending.since), rt.claims_made)
        };
        // What "Try again" starts anew, should this one fail (`anticheat_again`).
        if !errand.running_only {
            self.launcher.locked().asked_last = Some(errand.clone());
        }
        // As it was before the start, for whoever follows it.
        let (kept, asked, before) = (errand.clone(), orbiters_core::visited::now() as i64, machine.running().into_iter().map(|(pid, _)| pid).collect());
        let elsewhere = errand.destination.is_some();
        let notice = if errand.profile.is_some() { self.launcher_play_on(errand) } else { self.launcher_play(errand) };
        if !matches!(notice, Notice::Error(_)) {
            // Another start or place by now: the one kept is over, and so is the one that waited.
            self.launcher_forget_joining();
            let mut over = false;
            if elsewhere {
                let mut rt = self.launcher.locked();
                over = rt.pending.as_ref().is_some_and(|pending| pending.proof && Some(pending.since) == waiting);
                if over {
                    rt.pending = None;
                }
            }
            if over {
                self.joining_goes(None);
            }
            // A VRChat was started for it (one that ran took it otherwise).
            if self.launcher.locked().claims_made != claims {
                self.anticheat_follow(&machine, kept, asked, before);
            }
        }
        notice
    }

    /// Play: VRChat started, or the running one sent to the destination. With a profile (a Mac's start on a profile chosen,
    /// where one game runs at a time) it only starts: a game that runs, on that profile or another, refuses it.
    pub(super) fn launcher_play(self: &Shared, errand: Errand) -> Notice {
        let vr = errand.mode == LaunchMode::Vr && !errand.running_only;
        let machine = self.launcher_machine_now();
        let before = machine.as_mac().map(|mac| mac.vr_stops().0);
        let notice = self.launcher_play_now(errand);
        if let (true, Notice::Error(why)) = (vr, &notice) {
            // A start in the headset that never reached the engine: the guide says so too, where it is open.
            if let Some(mac) = machine.as_mac() {
                if before == Some(mac.vr_stops().0) {
                    mac.vr_stopped("", why, None);
                }
                self.publish_machine(|m| (m.vr.refused, m.vr.stopped) = mac.vr_stops());
            }
        }
        notice
    }

    fn launcher_play_now(self: &Shared, errand: Errand) -> Notice {
        self.addon_yields_start();
        let (mode, profile, scoped) = (errand.mode, errand.profile, errand.scoped());
        let (destination, account) = (errand.destination.clone(), errand.account.clone());
        let account = account.as_deref();
        if !self.view().launcher.possible.play {
            return Notice::Error(tr("VRChat runs on another device: Play works on the computer that runs it.").into());
        }
        // Ids come from the network (a friend's location, an invite) or over IPC: only VRChat's own grammar goes on.
        if destination.as_ref().is_some_and(|p| !orbiters_core::vrchat_launch::is_destination(&p.world_id, &p.instance_id)) {
            return Notice::Error(tr("VRChat does not know this world.").into());
        }
        // A destination from a signed-in account's list (a friend's room, an invite) goes only while that account is
        // the one signed in and on show: checked here and again right before the hand-off.
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        let machine = self.launcher_machine_now();
        // What a start needs first (a program to download), before anything is held.
        let ready = if machine.direct() && machine.installed() && machine.running().is_empty() {
            let repair = |step: Option<Option<u8>>| {
                self.launcher.locked().repairing = step;
                let trouble = machine.engine_problem().map(|problem| orbiters_core::launcher::EngineTrouble {
                    paths: problem.paths, action: problem.action, repairing: step.is_some(), percent: step.flatten(),
                });
                self.publish_machine(|parts| parts.engine_trouble = trouble);
            };
            match machine.make_ready(&|step| { self.publish_machine(|parts| parts.engine_setup = step); }, &repair, &self.quitting) {
                Ok(ready) => ready,
                Err(words) => return Notice::Error(words),
            }
        } else { None };
        // One start at a time: held from the look at the running VRChats to the start, so that two presses (or a press
        // and an invite's Accept, on their own threads) never start two; and none while one is starting.
        let mut started = self.launcher_started.locked();
        let running = machine.running();
        let settings = self.view().settings.launch.clone();
        if let (Some(profile), false) = (profile, running.is_empty()) {
            let roster = machine.roster().unwrap_or_default();
            let same = runs_with_profiles(machine.as_ref(), &roster).iter().any(|r| r.2 == Some(profile));
            return Notice::Error(if same { tr("VRChat is already running.").into() } else { tr(ONE_GAME).into() });
        }
        if !running.is_empty() {
            // Never a second VRChat: the running one goes there.
            let Some(place) = destination else { return Notice::Error(tr("VRChat is already running.").into()) };
            if machine.by_hand() {
                drop(started);
                if self.launcher_game_is_anothers(machine.as_ref(), account) {
                    return self.launcher_not_this_game(Errand { destination: Some(place), ..errand });
                }
                return carry::pressed_if(errand.pressed, || self.launcher_invite_self(&place, account));
            }
            let travel: Arc<dyn super::super::travel::Travel> = self.travel.locked().clone().unwrap_or_else(|| Arc::new(super::super::travel::Real));
            let agents = self.launcher_agents(machine.as_ref());
            // Only marked VRChats run: travel starts the person's own VRChat. That start is under the same
            // start lock (two Joins at once start one), and none while one is starting.
            // The route is decided once, from one look at the processes, and that route is the one taken.
            let processes = travel.running();
            let chosen = super::super::travel::route(false, &processes, &agents, |p| travel.whose(p));
            if chosen == super::super::travel::Route::Start && errand.running_only {
                // (The person's is gone, or only the assistant's run.)
                return no_longer_running();
            }
            if chosen == super::super::travel::Route::Start && self.launcher_start_way(machine.as_ref(), &errand, 0) != Way::Direct {
                // Beside the assistant's, and private: the start on the default profile, as chosen on Home.
                drop(started);
                return self.launcher_play_on(Errand { profile: Some(0), ..errand });
            }
            if chosen == super::super::travel::Route::Start {
                if started.is_some_and(|t| t.elapsed() < STARTING_FOR) {
                    return Notice::Error(tr("Starting VRChat…").into());
                }
                // The claim's own words: a start that never showed asks for a second press, and that is said here
                // (REQUEST15 third pass: it was turned into "Starting VRChat…" while it armed the second press).
                if let Err(notice) = self.launcher_claim(0, mode) {
                    return notice;
                }
            }
            // To the game that runs: nothing is started, and nothing is held while VRChat answers.
            let held = (chosen == super::super::travel::Route::Start).then_some(started);
            let errand = Errand { destination: Some(place), ..errand };
            let roster = machine.roster_now().unwrap_or_else(|| self.view().vrchat.runs.clone());
            let went = self.launcher_hand(machine.as_ref(), travel.as_ref(), chosen, &processes, &agents, &errand, None, true);
            // Followed by its VRChat's own log until it is there ([`Arriving`]).
            match &went {
                Ok(super::super::travel::Went::Direct) => self.launcher_follow_arrival(&errand, super::super::travel::the_persons(&processes, &agents, travel.as_ref()), Vec::new(), &roster, true),
                Ok(super::super::travel::Went::Invited(super::super::travel::Detour::InGame)) => self.launcher_follow_invite(&errand, super::super::travel::the_persons(&processes, &agents, travel.as_ref()), &roster),
                Ok(super::super::travel::Went::Started) => self.launcher_follow_arrival(&errand, None, processes.clone(), &[], true),
                _ => {}
            }
            if let Some(mut started) = held {
                if matches!(went, Ok(super::super::travel::Went::Started)) {
                    *started = Some(Instant::now());
                } else {
                    self.launcher_unclaim_last_if(true);
                }
            }
            return self.launcher_handed(&errand, went);
        }
        if machine.by_hand() {
            return self.launcher_play_by_hand(machine.as_ref(), errand, &mut started, ready);
        }
        if started.is_some_and(|t| t.elapsed() < STARTING_FOR) {
            return Notice::Error(tr("Starting VRChat…").into());
        }
        if errand.running_only {
            return no_longer_running();
        }
        if !machine.installed() {
            return Notice::Error(tr("VRChat was not found on this computer. Install it from Steam, or start it once.").into());
        }
        let way = self.launcher_start_way(machine.as_ref(), &errand, 0);
        if let Some(said) = self.launcher_profile_mismatch(&errand, 0) {
            return said;
        }
        if !matches!(way, Way::Direct | Way::AfterProof) {
            return nobodys();
        }
        let with_it = destination.as_ref().filter(|_| way == Way::Direct);
        let mut args = orbiters_core::vrchat_launch::arguments(mode, &settings, with_it.map(|p| (p.world_id.as_str(), p.instance_id.as_str())));
        // The window VRChat saved (read while none runs): kept before a VR start shrinks it, given back to Desktop.
        let saved = machine.saved_window();
        let mut keep_window = None;
        match mode {
            // A window chosen in Home's Options is the one asked for: nothing given back over it.
            LaunchMode::Desktop if settings.chosen(0).sets_window() => {}
            LaunchMode::Desktop => {
                let extra = desktop_window(saved, settings.desktop_window);
                let link = args.iter().position(|a| a.starts_with("vrchat://")).unwrap_or(args.len());
                args.splice(link..link, extra);
            }
            LaunchMode::Vr if settings.tiny_window_on(0) => keep_window = saved.filter(SavedWindow::normal).filter(|w| settings.desktop_window != Some(*w)),
            LaunchMode::Vr => {}
        }
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        // Claimed before the start, under the start lock: no other start can take profile 0 meanwhile. A refused claim
        // (another start under way, on any profile) starts nothing (REQUEST15 second pass, blocker 6).
        let claim = match self.launcher_claim(0, mode) {
            Ok(id) => id,
            Err(notice) => return notice,
        };
        self.launcher_start_begins(mode, 0);
        // The VRChats there before the start (a bridge's session may run): the one it opens is none of them.
        let before: Vec<u32> = machine.running().into_iter().map(|(pid, _)| pid).collect();
        // VR play's favourite headset into SteamVR's settings while it is closed (batch 1216): VRChat's start starts SteamVR.
        if mode == LaunchMode::Vr {
            crate::vr_start::settle(self, true);
        }
        match machine.start(&args) {
            Ok(()) => {
                crate::vr_start::after_start(self, mode == LaunchMode::Desktop);
                if mode == LaunchMode::Vr {
                    self.steamvr_is_expected();
                }
                if way == Way::AfterProof {
                    self.launcher_join_after(machine.as_ref(), errand, Vec::new());
                } else if with_it.is_some() {
                    // Gone with the start: its log says whether VRChat opened there ([`Arriving`]).
                    self.launcher_follow_arrival(&errand, None, before, &[], true);
                }
                *started = Some(Instant::now());
                drop(started);
                self.publish_machine(|m| m.game = Game::Starting(mode));
                if settings.last_mode != mode || keep_window.is_some() {
                    self.update_settings(|s| {
                        s.launch.last_mode = mode;
                        if keep_window.is_some() {
                            s.launch.desktop_window = keep_window;
                        }
                    });
                }
                Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch }
            }
            Err(words) => {
                self.launcher_unclaim(claim);
                self.launcher_start_fails(&words);
                Notice::Error(tr!("VRChat could not be started: {reason}", reason = words))
            }
        }
    }

    /// Says at once that VRChat is being started, before it is: the start itself takes a second or more, and what the person sees
    /// after their press waits for this. Safe under the start lock: nothing that follows the state takes it.
    pub(super) fn launcher_start_begins(&self, mode: LaunchMode, profile: u32) {
        let at_ms = crate::controller::unix_ms() as i64;
        self.publish_machine(|m| m.last_start = Some(orbiters_core::launcher::LastStart { at_ms, mode, profile, failed: None }));
    }

    /// The start said last ([`Self::launcher_start_begins`]) did not happen, and why (no words: it was given up).
    pub(super) fn launcher_start_fails(&self, why: &str) {
        self.publish_machine(|m| {
            if let Some(start) = m.last_start.as_mut().filter(|s| s.failed.is_none()) {
                start.failed = Some(why.to_string());
            }
        });
    }

    /// Claims `profile` for a start that is about to be made, called under the start lock (`launcher_started`): refused
    /// while another start holds any profile (one start at a time) or a marked VRChat holds this one. The claim
    /// keeps every other start of Orbiters off that profile until a VRChat on it is seen (REQUEST15 fix B4).
    /// This computer's machine now.
    /// Its own lock, held only to clone it: read under the launcher's lock, and by the state's observers that a publish
    /// made under the launcher's lock runs (batch 1211: taking the launcher's lock there again stopped the launcher).
    pub(in crate::controller) fn launcher_machine_now(&self) -> Arc<dyn Machine> {
        self.launcher_machine.locked().clone()
    }

    /// The lock starts are made under.
    pub(in crate::controller) fn launcher_started_lock(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.launcher_started.locked()
    }

    pub(in crate::controller) fn launcher_claim(&self, profile: u32, mode: LaunchMode) -> Result<u64, Notice> {
        self.launcher_claim_as(profile, mode, true)
    }

    /// [`Self::launcher_claim`] for a start nobody pressed (an agent's): a lapsed start on the profile is never
    /// overridden by it.
    pub(in crate::controller) fn launcher_claim_unattended(&self, profile: u32, mode: LaunchMode) -> Result<u64, Notice> {
        self.launcher_claim_as(profile, mode, false)
    }

    pub(super) fn launcher_claim_as(&self, profile: u32, mode: LaunchMode, person: bool) -> Result<u64, Notice> {
        if self.sides.marks().iter().any(|m| m.profile == profile) {
            return Err(Notice::Error(tr!("The assistant's VRChat uses profile {n}: choose another profile.", n = profile)));
        }
        let mut rt = self.launcher.locked();
        if rt.starting.iter().any(Claim::holds) {
            return Err(Notice::Error(tr("Starting VRChat…").into()));
        }
        // A start on this profile that never showed (past its time): not started again behind its back. The person is
        // told once; a press again within a few seconds says it is not coming, and starts.
        let now = Instant::now();
        // Past its lapse, an agent's start may take the profile; a person is always asked first.
        if !person {
            rt.starting.retain(|c| c.profile != profile || c.kept());
        }
        if let Some(lapsed) = rt.starting.iter_mut().find(|c| c.profile == profile) {
            match lapsed.confirm_by {
                Some(by) if person && now < by => {
                    let id = lapsed.id;
                    rt.starting.retain(|c| c.id != id);
                }
                _ => {
                    if person {
                        lapsed.confirm_by = Some(now + CONFIRM_WITHIN);
                    }
                    let minutes = (lapsed.at.elapsed().as_secs() / 60).max(1);
                    return Err(Notice::Error(tr!(
                        "VRChat was asked to start on profile {n} {m} min ago and has not shown up yet. If it is not coming, press Play again to start it anyway.",
                        n = profile,
                        m = minutes
                    )));
                }
            }
        }
        rt.claims_made += 1;
        let id = rt.claims_made;
        rt.starting.push(Claim { profile, mode, at: now, id, confirm_by: None });
        Ok(id)
    }

    /// Ends the claims of `observed` (those that existed before the look that read `runs`) whose profile `runs` shows
    /// running. A claim made after that look (a start while an old VRChat of the same profile was quitting) is never
    /// ended by it (REQUEST15 second pass, blocker 6). Returns the claims still holding, for the profile choice.
    pub(in crate::controller) fn launcher_retire_claims(&self, observed: &[u64], runs: &[(u32, bool, Option<u32>)]) -> Vec<(u32, LaunchMode)> {
        let mut rt = self.launcher.locked();
        rt.starting.retain(|c| !(observed.contains(&c.id) && runs.iter().any(|r| r.2 == Some(c.profile))));
        rt.starting.iter().filter(|c| c.holds()).map(|c| (c.profile, c.mode)).collect()
    }

    /// A start that did not happen gives its claim back.
    pub(in crate::controller) fn launcher_unclaim(&self, id: u64) {
        self.launcher.locked().starting.retain(|c| c.id != id);
    }

    /// [`Self::launcher_unclaim`] of the newest claim, when `made`.
    pub(super) fn launcher_unclaim_last_if(&self, made: bool) {
        if made {
            let mut rt = self.launcher.locked();
            let last = rt.claims_made;
            rt.starting.retain(|c| c.id != last);
        }
    }

    /// Whether a start holds `profile`, or one that never showed still bars it (lapsed, not yet confirmed by the person).
    pub(in crate::controller) fn launcher_profile_barred(&self, profile: u32) -> bool {
        self.launcher.locked().starting.iter().any(|c| c.kept() && c.profile == profile)
    }

    /// Whether a start holds `profile` now.
    pub(in crate::controller) fn launcher_claimed(&self, profile: u32) -> bool {
        self.launcher.locked().starting.iter().any(|c| c.holds() && c.profile == profile)
    }

    /// Home's Play with a profile chosen (REQUEST15 7a): a VRChat on `profile`, beside the ones running on other profiles
    /// (VRChat's own launcher with `--profile`), never a second one on the same profile. Through Steam when none runs.
    /// With Home's Where (REQUEST20 2), right into `destination`: its link goes last ([`vrchat_launch::arguments_on`]);
    /// one from the list of `account` (an invite, a friend's room) goes only while that account is signed in and on show.
    ///
    /// [`vrchat_launch::arguments_on`]: orbiters_core::vrchat_launch::arguments_on
    pub(super) fn launcher_play_on(self: &Shared, errand: Errand) -> Notice {
        self.addon_yields_start();
        let (mode, profile, scoped) = (errand.mode, errand.profile.unwrap_or(0), errand.scoped());
        let (destination, account) = (errand.destination.clone(), errand.account.clone());
        let account = account.as_deref();
        if !self.view().launcher.possible.play {
            return Notice::Error(tr("VRChat runs on another device: Play works on the computer that runs it.").into());
        }
        if orbiters_core::vrchat_launch::main_profile(u64::from(profile)).is_none() {
            return Notice::Error(tr("VRChat does not know this profile.").into());
        }
        // Only VRChat's own grammar goes on, as Play's (a destination comes from the network or over IPC).
        if destination.as_ref().is_some_and(|p| !orbiters_core::vrchat_launch::is_destination(&p.world_id, &p.instance_id)) {
            return Notice::Error(tr("VRChat does not know this world.").into());
        }
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        let machine = self.launcher_machine_now();
        if machine.by_hand() {
            // A Mac: one VRChat at a time, on the profile chosen (a game the person starts by hand takes none).
            return if machine.direct() {
                self.launcher_play(errand)
            } else if profile == 0 {
                self.launcher_play(Errand { profile: None, ..errand })
            } else {
                Notice::Error(tr("On a Mac, VRChat runs one profile, through Obelisk.").into())
            };
        }
        // The same start lock as Play: from the look at the running VRChats to the start, two presses start one.
        let mut started = self.launcher_started.locked();
        let view = self.view();
        let runs = runs_with_profiles(machine.as_ref(), &view.vrchat.runs);
        if runs.iter().any(|r| r.2 == Some(profile)) {
            // A place chosen while VRChat runs on this profile goes into that game (owner's decision, 2026-12-03: Where is useful in
            // game; a public place as its link, another as an invite to oneself); nothing else starts a second game on it.
            if errand.destination.is_some() {
                drop(started);
                // (Play's own way into the game that runs: no profile to start, never a second game.)
                return self.launcher_play(Errand { profile: None, running_only: true, ..errand });
            }
            return Notice::Error(tr!("VRChat already runs on profile {n}: choose another profile to start one more.", n = profile));
        }
        // A VRChat whose profile is not known yet could be on this one: wait until it says (a few seconds). One that has
        // still not said after a minute (its log never named it) does not hold Play for its whole life: the person is
        // told, and a second press starts anyway.
        let unknown: Vec<u32> = runs.iter().filter(|r| r.2.is_none()).map(|r| r.0).collect();
        if !unknown.is_empty() {
            let now = Instant::now();
            let mut rt = self.launcher.locked();
            rt.unknown_since.retain(|pid, _| unknown.contains(pid));
            // Every unknown one must have had its minute: a VRChat starting now is not passed because an older one
            // never said its profile (REQUEST15 fourth pass).
            let newest = unknown.iter().map(|pid| *rt.unknown_since.entry(*pid).or_insert(now)).max().unwrap_or(now);
            if now.duration_since(newest) < UNKNOWN_WAIT {
                return Notice::Error(tr("A VRChat is starting and has not said its profile yet: try again in a moment.").into());
            }
            // The confirmation is for these very VRChats: another one appearing (or one going) asks again.
            let mut set = unknown.clone();
            set.sort_unstable();
            match &rt.unknown_confirm {
                Some((p, by, seen)) if *p == profile && now < *by && *seen == set => rt.unknown_confirm = None,
                _ => {
                    rt.unknown_confirm = Some((profile, now + CONFIRM_WITHIN, set));
                    let minutes = (now.duration_since(newest).as_secs() / 60).max(1);
                    return Notice::Error(tr!(
                        "A VRChat running for {m} min has not said its profile. If it is not on profile {n}, press Play again to start anyway.",
                        m = minutes,
                        n = profile
                    ));
                }
            }
        }
        if runs.is_empty() && started.is_some_and(|t| t.elapsed() < STARTING_FOR) {
            return Notice::Error(tr("Starting VRChat…").into());
        }
        if !machine.installed() {
            return Notice::Error(tr("VRChat was not found on this computer. Install it from Steam, or start it once.").into());
        }
        let settings = view.settings.launch.clone();
        // VRChat's saved window is one for all its profiles: the same care as Play's.
        let saved = machine.saved_window();
        let mut keep_window = None;
        let window = match mode {
            LaunchMode::Desktop => desktop_window(saved, settings.desktop_window),
            LaunchMode::Vr => {
                if runs.is_empty() && settings.tiny_window_on(profile) {
                    keep_window = saved.filter(SavedWindow::normal).filter(|w| settings.desktop_window != Some(*w));
                }
                Vec::new()
            }
        };
        // A private destination goes with the start, or after it, by the one rule.
        let way = self.launcher_start_way(machine.as_ref(), &errand, profile);
        if let Some(said) = self.launcher_profile_mismatch(&errand, profile) {
            return said;
        }
        if !matches!(way, Way::Direct | Way::AfterProof) {
            return nobodys();
        }
        let with_it = destination.as_ref().filter(|_| way == Way::Direct);
        let args = orbiters_core::vrchat_launch::arguments_on(mode, &settings, window, profile, with_it.map(|p| (p.world_id.as_str(), p.instance_id.as_str())));
        // Checked again right before the hand-off: the account may have changed while VRChat's runs were looked at.
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        // The claim is made before the start and while the start lock is held: a second press, Go there or an agent
        // sees it from the moment this one decided (REQUEST15 fix B4).
        let claim = match self.launcher_claim(profile, mode) {
            Ok(id) => id,
            Err(notice) => return notice,
        };
        // (Beside one that runs, there is a game to look at: no show.)
        if runs.is_empty() {
            self.launcher_start_begins(mode, profile);
        }
        if mode == LaunchMode::Vr && runs.is_empty() {
            crate::vr_start::settle(self, true);
        }
        let result = if runs.is_empty() { machine.start(&args) } else { machine.start_beside(&args) };
        if result.is_err() {
            self.launcher_unclaim(claim);
        } else {
            crate::vr_start::after_start(self, mode == LaunchMode::Desktop);
            if mode == LaunchMode::Vr {
                self.steamvr_is_expected();
            }
        }
        match result {
            Ok(()) => {
                if way == Way::AfterProof {
                    self.launcher_join_after(machine.as_ref(), errand, runs.iter().map(|run| run.0).collect());
                } else if with_it.is_some() {
                    // Gone with the start: its log says whether VRChat opened there ([`Arriving`]).
                    self.launcher_follow_arrival(&errand, None, runs.iter().map(|run| run.0).collect(), &[], true);
                }
                *started = Some(Instant::now());
                drop(started);
                self.publish_machine(|m| {
                    if runs.is_empty() {
                        m.game = Game::Starting(mode);
                    }
                    match m.profiles.iter_mut().find(|p| p.profile == profile) {
                        Some(p) => p.starting = Some(mode),
                        None => {
                            m.profiles.push(orbiters_core::launcher::GameProfile { profile, starting: Some(mode), ..Default::default() });
                            m.profiles.sort_by_key(|p| p.profile);
                        }
                    }
                });
                if settings.last_mode != mode || keep_window.is_some() {
                    self.update_settings(|s| {
                        s.launch.last_mode = mode;
                        if keep_window.is_some() {
                            s.launch.desktop_window = keep_window;
                        }
                    });
                }
                Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch }
            }
            Err(words) => {
                if runs.is_empty() {
                    self.launcher_start_fails(&words);
                }
                Notice::Error(tr!("VRChat could not be started: {reason}", reason = words))
            }
        }
    }

    /// Accepted invites: hidden at VRChat once their own account is in their instance (having moved there after the
    /// press); a hide that failed is tried again a minute later. After [`ARRIVE_WITHIN`] without arriving, the card comes
    /// back, in its own account's list only.
    pub(super) fn launcher_settle_accepted(&self, client: Option<&Arc<ClientLock>>, by: Option<&By>) {
        let view = self.view();
        let shown = match &view.launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        let here = match &view.launcher.me {
            Some(me) => match &me.whereabouts {
                Whereabouts::World(p) => Some((p.world_id.clone(), p.instance_id.clone())),
                _ => None,
            },
            None => None,
        };
        let (hide, back) = {
            let mut rt = self.launcher.locked();
            if rt.accepted.is_empty() {
                return;
            }
            let arrived = |a: &Accepted| a.invite.place.as_ref().is_some_and(|p| here.as_ref().is_some_and(|(w, i)| *w == p.world_id && *i == p.instance_id)) && (a.from != here || a.moved);
            let mut hide = Vec::new();
            let mut back = Vec::new();
            for mut a in std::mem::take(&mut rt.accepted) {
                if here.is_some() && a.from != here {
                    a.moved = true;
                }
                if shown.as_deref() != Some(a.owner.as_str()) {
                    // Another account's list is on show: nothing of this one's is hidden or shown with it (an account
                    // change drops them all; this covers a list still being replaced).
                    rt.accepted.push(a);
                } else if a.hide_failures > 0 || arrived(&a) {
                    if a.hide_again.is_none_or(|t| Instant::now() >= t) {
                        hide.push(a);
                    } else {
                        rt.accepted.push(a);
                    }
                } else if a.at.elapsed() > ARRIVE_WITHIN {
                    back.push(a);
                } else {
                    rt.accepted.push(a);
                }
            }
            // While their hide is on the way they still count as accepted (a repeated notification stays out).
            rt.hiding = hide.iter().map(|a: &Accepted| a.invite.id.clone()).collect();
            (hide, back)
        };
        for mut a in hide {
            // With the owner's own session only, under the lock the hide takes.
            let mut again = true;
            let done = client.is_some_and(|client| {
                // Part of the press that accepted it.
                carry::pressed_if(a.pressed, || {
                    send_as(client, &a.owner, |c| match c.hide_notification(&a.invite.id) {
                        Err(Error::NotFound) => Ok(()),
                        // Through another computer it is asked for again only where nothing of it was sent.
                        Err(e) => {
                            again = !c.goes_through() || e.never_left() || matches!(e, Error::RateLimited(_));
                            Err(e)
                        }
                        done => done,
                    })
                })
                .is_ok()
            });
            if !done && again {
                a.hide_failures += 1;
                a.hide_again = Some(Instant::now() + HIDE_AGAIN);
                if a.hide_failures < HIDE_TRIES {
                    self.launcher.locked().accepted.push(a);
                } else {
                    log_warn!("launcher: an accepted invite could not be hidden at VRChat after {HIDE_TRIES} tries", HIDE_TRIES = HIDE_TRIES); // i18n: not shown (a log line)
                }
            }
        }
        self.launcher.locked().hiding.clear();
        if let (false, Some(by)) = (back.is_empty(), by) {
            self.publish_launcher(by, |l| {
                for a in back {
                    // Its own account's list only (checked again: the list may have changed meanwhile).
                    if !matches!(&l.source, Source::SignedIn { user_id, .. } if *user_id == a.owner) {
                        continue;
                    }
                    if !l.invites.iter().any(|i| i.id == a.invite.id) {
                        l.invites.push(a.invite);
                    }
                }
                l.invites.sort_by_key(|i| std::cmp::Reverse(i.received_at));
            });
        }
    }

    /// A Mac where VRChat is not set up: what runs it is downloaded and checked, the person signs in to Steam, VRChat
    /// downloads, each step shown on Home; then it is played on `profile` (the one last asked for), without another press.
    /// One at a time.
    pub(super) fn launcher_install_engine(self: &Shared, profile: u32) -> Option<Notice> {
        let machine = self.launcher_machine_now();
        if !machine.by_hand() {
            return None;
        }
        {
            // The press last made; one that only goes on with the set-up of the same profile keeps where that one goes.
            let mut rt = self.launcher.locked();
            if rt.queued.as_ref().is_none_or(|(queued, _)| queued.profile.unwrap_or(0) != profile) {
                rt.queued = Some((Errand::plain(LaunchMode::Desktop, Some(profile)), Instant::now()));
            }
        }
        if !machine.installed() {
            let mut first = false;
            self.publish_machine(|m| {
                first = matches!(m.engine_setup, None | Some(EngineSetup::Failed(_)));
                if first {
                    m.engine_setup = Some(EngineSetup::Downloading { percent: 0 });
                }
            });
            if !first {
                return None;
            }
            let step = |step: EngineSetup| {
                self.publish_machine(|m| m.engine_setup = Some(step));
            };
            use super::super::downloads;
            let stop = downloads::begin(downloads::ENGINE);
            stop.fetch_or(self.quitting.load(Ordering::Relaxed), Ordering::Relaxed);
            let done = machine.install_engine(&step, &stop);
            downloads::ended(downloads::ENGINE);
            if let Err(words) = done {
                // The person's own Stop (or the app quits): as before the press, and nothing plays by itself later.
                if stop.load(Ordering::Relaxed) {
                    self.launcher.locked().queued = None;
                    self.publish_machine(|m| m.engine_setup = None);
                    return None;
                }
                self.publish_machine(|m| m.engine_setup = Some(EngineSetup::Failed(words.clone())));
                return Some(Notice::Error(tr!("VRChat could not be set up: {reason}", reason = words)));
            }
        }
        self.launcher.locked().play_when_ready = Some(Instant::now());
        self.publish_machine(|m| m.engine_setup = None);
        let opened = if machine.direct() { None } else { machine.open_engine().err().map(Notice::Error) };
        self.launcher_game(machine.as_ref());
        opened
    }

    /// A Mac: VRChat started on `profile` by the engine itself; or, where it cannot be, Obelisk opened for the person to
    /// press Play in (no profile then), the destination waiting for the game.
    /// `started` is the start's lock, held by [`Self::launcher_play`].
    pub(super) fn launcher_play_by_hand(self: &Shared, machine: &dyn Machine, errand: Errand, started: &mut Option<Instant>, ready: Option<EngineStatus>) -> Notice {
        let direct = machine.direct();
        let mode = errand.mode;
        // In the headset only where the engine does that and the person turned it on. Asked for without, it never becomes a desktop start by itself: that one
        // has its own button. (Where the person starts the game by hand, none has a mode.)
        let vr = self.launcher_mac_vr();
        log_info!("VRChat's start: asked for in {mode}, VR here: {vr}, running: {running}", mode = Word(mode_word(mode)), vr = vr, running = !machine.running().is_empty()); // i18n: not shown (the log)
        if direct && !errand.running_only && mode == LaunchMode::Vr && !vr {
            if self.view().settings.launch.mac_vr {
                return Notice::Error(tr("What runs VRChat on this Mac cannot start it in a headset yet.").into());
            }
            return Notice::Error(tr("VRChat was not started: VR is off on this Mac. Turn it on in Settings, Play VRChat, or play in Desktop.").into());
        }
        let profile = errand.profile.unwrap_or(0);
        let destination = errand.destination.clone();
        let account = errand.account.clone();
        let account = account.as_deref();
        // Started by N4N0 itself, straight into the destination, as on a PC (or without it, when that one goes after the start).
        let way = if direct { self.launcher_start_way(machine, &errand, profile) } else { Way::Direct };
        if let Some(said) = self.launcher_profile_mismatch(&errand, profile).filter(|_| direct) {
            return said;
        }
        let given = matches!(way, Way::Direct | Way::AfterProof);
        let args = if direct {
            let settings = self.view().settings.launch.clone();
            let there = destination.as_ref().filter(|_| way == Way::Direct).map(|p| (p.world_id.as_str(), p.instance_id.as_str()));
            let asked = orbiters_core::vrchat_launch::arguments_on(mode, &settings, Vec::new(), profile, there);
            machine.set_render_percent(settings.mac_render_percent);
            if let Some(mac) = machine.as_mac() {
                *mac.vr_link.locked() = settings.mac_vr_link.unwrap_or_default();
                *mac.vr_quality.locked() = settings.mac_vr_quality;
            }
            match mode {
                LaunchMode::Vr => orbiters_core::mac_vr::game_arguments(asked),
                LaunchMode::Desktop => orbiters_core::obelisk::game_arguments_after(asked, machine.saved_window(), machine.as_mac().and_then(MacMachine::whole_screen), settings.mac_fps),
            }
        } else {
            Vec::new()
        };
        let under_way = started.is_some_and(|t| t.elapsed() < MAC_STARTING_FOR) || machine.starting();
        if errand.running_only && !under_way {
            return no_longer_running();
        }
        if direct && !machine.installed() {
            // Not set up yet: the set-up starts (or goes on), and the game follows it, into where this press goes.
            if destination.is_some() && !given {
                return nobodys();
            }
            // (Nor does one in the headset turn into the plain start that follows a set-up.)
            if destination.is_some() || mode == LaunchMode::Vr {
                self.launcher.locked().queued = Some((errand, Instant::now()));
            }
            self.launcher_action(Action::InstallEngine { profile }, false);
            return Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch };
        }
        if machine.engine_missing() {
            let _ = machine.open_engine();
            return Notice::Error(tr("VRChat runs on a Mac through Obelisk, a free app. Get it, turn on Beta versions in its settings, then download VRChat in it.").into());
        }
        if !machine.installed() {
            let _ = machine.open_engine();
            return Notice::Error(tr("Download VRChat in Obelisk (with Beta versions on in its settings), then come back.").into());
        }
        // A second Play while the first start is under way starts nothing again, and keeps the destination the first
        // asked for (a plain Play asks for none); a new destination replaces it.
        if under_way {
            // Another profile's: one start at a time, and nothing of this one goes to the account of that one. (One for the
            // game that starts goes to its own account, as an invite to oneself, whichever profile that is.)
            let newest = machine.newest_profile().unwrap_or(0);
            if direct && !errand.running_only && newest != profile {
                return Notice::Error(tr("Starting VRChat…").into());
            }
            if destination.is_some() {
                let profile = direct.then_some(newest).or(errand.profile);
                let errand = Errand { profile, ..errand };
                // Into a game already on its way it is a hand-off, not a start: a private place waits for that game's proof.
                if way == Way::AfterProof || (errand.private() && self.launcher_several(machine, profile)) {
                    self.launcher_join_after(machine, errand, Vec::new());
                } else {
                    self.launcher.locked().pending = Some(Pending { errand, since: Instant::now(), proof: false, before: Vec::new(), launch: None, seen: None });
                }
            }
            return Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch };
        }
        machine.set_render_percent(self.view().settings.launch.mac_render_percent);
        machine.set_mouse_and_camera(self.view().settings.orbit.mac_mouse_and_camera);
        // Checked on what is launched: the account that is signed in, and the one of the profile it starts on.
        if errand.scoped() && !self.launcher_live(account) {
            return changed_account();
        }
        if !given {
            return nobodys();
        }
        // (Where the person starts it by hand in another app, that app is what they look at.)
        if direct {
            self.launcher_start_begins(mode, profile);
        }
        // A destination is of the account it was asked on: a start of it again is too.
        match machine.start_for(&args, &errand, ready) {
            Ok(()) => {
                // Bound to the account it was asked on.
                *started = Some(Instant::now());
                log_info!("VRChat's start: under way in {mode}", mode = Word(mode_word(mode))); // i18n: not shown (the log)
                // The programs the person starts with VRChat, as on a PC. (Obelisk's own window opened for a start by hand starts none.)
                if direct {
                    // (In the headset too: a Mac's list has one switch for both.)
                    crate::vr_start::after_start(self, true);
                    if self.view().settings.launch.last_mode != mode {
                        self.update_settings(|s| s.launch.last_mode = mode);
                    }
                }
                // A game the person starts by hand takes its destination as an invite once it is up.
                if way == Way::AfterProof {
                    self.launcher_join_after(machine, errand.clone(), Vec::new());
                } else {
                    self.launcher.locked().pending = (!direct && destination.is_some()).then(|| Pending { errand: errand.clone(), since: Instant::now(), proof: false, before: Vec::new(), launch: None, seen: None });
                }
                self.publish_machine(|m| if direct { starting_on(m, profile, mode) } else { m.game = Game::Starting(LaunchMode::Desktop) });
                Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch }
            }
            Err(words) => {
                if direct {
                    self.launcher_start_fails(&words);
                }
                Notice::Error(tr!("VRChat could not be started: {reason}", reason = words))
            }
        }
    }

}
