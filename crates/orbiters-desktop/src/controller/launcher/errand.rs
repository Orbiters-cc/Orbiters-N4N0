use super::*;
use orbiters_core::vrchat_api::through::carry;

/// What one press asks for, whole: carried as one thing through every hand-off (a start, a set-up that comes first, a game
/// that is still coming up), so that no part of it is ever used with another press's.
#[derive(Clone, Debug, PartialEq)]
pub struct Errand {
    pub(super) mode: LaunchMode,
    /// The profile chosen; `None`: none was (the default one for a start, whichever runs for a game that does).
    pub(super) profile: Option<u32>,
    pub(super) destination: Option<Place>,
    /// The VRChat account whose list it was pressed on.
    pub(super) account: Option<String>,
    /// The destination is that account's alone, whatever its instance is (an invite's, one made for it).
    pub(super) bound: bool,
    /// Into the game that runs or starts only: none is ever started for it.
    pub(super) running_only: bool,
    /// The invite it accepts.
    pub(super) invite: Option<String>,
    /// Pressed again for a place that was not delivered: into the VRChat that runs on its profile, when one does.
    pub(super) again: bool,
    /// The Orbiters member who asked for it, and when: what is said of it on its way is theirs alone.
    pub(super) asked: Option<Stamp>,
    /// A person pressed it: what it sends VRChat, on whichever thread it goes on, may go through another of their computers.
    pub(super) pressed: bool,
}

impl Errand {
    /// VRChat's own start.
    pub(super) fn plain(mode: LaunchMode, profile: Option<u32>) -> Self {
        Errand { mode, profile, destination: None, account: None, bound: false, running_only: false, invite: None, again: false, asked: None, pressed: carry::is_pressed() }
    }

    pub(super) fn to(self, destination: Option<Place>, account: Option<&str>) -> Self {
        Errand { destination, account: account.map(str::to_owned), ..self }
    }

    /// A destination of a signed-in account's list: it goes only while that account is the one signed in and on show.
    pub(super) fn scoped(&self) -> bool {
        self.destination.is_some() && self.account.is_some()
    }

    /// The account its destination is of, for a start that may be made again.
    pub(super) fn owner(&self) -> Option<&str> {
        self.account.as_deref().filter(|_| self.destination.is_some())
    }

    /// Whose what is said of its destination on its way is: its account's, for the member who asked; nobody's (`Ok(None)`) for
    /// a public one asked for on no account's list. `Err`: an account's, and by whom is not known: it is said to nobody.
    pub(super) fn by(&self) -> Result<Option<By>, ()> {
        if !self.private() && self.owner().is_none() {
            return Ok(None);
        }
        match (&self.asked, self.owner()) {
            (Some(stamp), Some(user)) => Ok(Some(By { stamp: stamp.clone(), user: user.to_owned() })),
            _ => Err(()),
        }
    }

    /// Whether its destination is not everyone's.
    pub(super) fn private(&self) -> bool {
        self.destination.as_ref().is_some_and(|place| self.bound || !orbiters_core::vrchat_launch::is_public_instance(&place.instance_id))
    }
}

/// A destination asked for with a VRChat that is still coming up: it goes there once that one is up, or once that very one's
/// own log proves its account.
#[derive(Clone, Debug)]
pub(super) struct Pending {
    pub(super) errand: Errand,
    pub(super) since: Instant,
    /// It goes only to a VRChat proven to be its account's ([`Way::AfterProof`]).
    pub(super) proof: bool,
    /// The VRChats that ran before the start it waits for: none of them is it.
    pub(super) before: Vec<u32>,
    /// That start, where starts are followed as this machine's own.
    pub(super) launch: Option<u64>,
    /// That VRChat, once it was seen, and since when: no other one is it.
    pub(super) seen: Option<(u32, Instant)>,
}

/// What a look at the VRChats that run says of a [`Pending`].
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Waited {
    Wait(JoinStep),
    Deliver,
    /// Forgotten: the game was not started.
    Over,
    Failed(JoinFailure),
}

impl Pending {
    /// `newest`: the machine's newest start ([`Machine::newest_launch`]); `starting`: it is still under way; `trouble`: why
    /// the log of a VRChat that runs, and has had the time to make one, cannot be read.
    pub(super) fn look(&mut self, newest: Option<(u64, Option<u32>)>, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown], starting: bool, trouble: Option<&LogTrouble>) -> Waited {
        if !self.proof && self.since.elapsed() > PENDING_FOR {
            return Waited::Over;
        }
        if self.launch.is_some_and(|mine| newest.is_some_and(|(id, _)| id != mine)) {
            return Waited::Failed(JoinFailure::Elsewhere);
        }
        let process = newest.filter(|_| self.launch.is_some()).and_then(|(_, pid)| pid);
        let found = match self.seen {
            // (The start followed says it became another process than the one seen: that one is not it.)
            Some((pid, _)) if process.is_some_and(|said| said != pid) => return Waited::Failed(JoinFailure::Elsewhere),
            Some((pid, at)) => match runs.iter().find(|run| run.0 == pid) {
                Some(run) => Some(run),
                // One that went as soon as it came: a PC's start may have another come in its place, for a while.
                None if self.launch.is_none() && at.elapsed() < AGAIN_WITHIN => {
                    self.seen = None;
                    self.since = Instant::now().checked_sub(PENDING_FOR - AGAIN_WITHIN).unwrap_or(self.since);
                    return Waited::Wait(JoinStep::Starting);
                }
                None => return Waited::Failed(JoinFailure::Gone),
            },
            // The start followed is the one that became this process; elsewhere, the VRChat that came on its profile since.
            None => runs.iter().filter(|run| !self.before.contains(&run.0)).find(|run| match self.launch {
                Some(_) => process == Some(run.0),
                None => !self.proof || run.2 == self.errand.profile,
            }),
        };
        let Some(&(pid, _, profile)) = found else {
            // Up, and nothing of it can be read: not even its profile.
            if let Some(trouble) = trouble.filter(|_| self.proof && runs.iter().any(|run| run.2.is_none() && !self.before.contains(&run.0))) {
                return Waited::Failed(JoinFailure::Log(trouble.clone()));
            }
            return match self.proof && self.since.elapsed() > PENDING_FOR && !starting {
                true => Waited::Failed(JoinFailure::Gone),
                false => Waited::Wait(JoinStep::Starting),
            };
        };
        // Asked for with a start on another profile than the one that is up: not this game's.
        if self.errand.profile.is_some_and(|asked| profile.is_some_and(|on| on != asked)) {
            return Waited::Failed(JoinFailure::Elsewhere);
        }
        if !self.proof {
            return Waited::Deliver;
        }
        let since = self.seen.get_or_insert((pid, Instant::now())).1;
        let said = roster.iter().find(|r| r.pid == pid && r.profile_known && Some(r.profile) == self.errand.profile);
        match orbiters_core::vrchat_launch::way(true, self.errand.owner(), To::Running { several: true, proven: said.and_then(|r| r.account_id.as_deref()) }) {
            // Proven, and in no world yet: VRChat drops a link that comes before it is in one (2026-12-02, Home's Where
            // landed home), so it waits for its log to say it entered the first (once a long load is over, it goes all the
            // same: the arrival is checked after).
            Way::Direct if said.is_some_and(|r| r.travels.read && !r.travels.entered) && since.elapsed() < ENTER_WITHIN => Waited::Wait(JoinStep::Entering),
            Way::Direct => Waited::Deliver,
            Way::OtherAccount => Waited::Failed(JoinFailure::OtherAccount),
            _ => match trouble {
                Some(trouble) if since.elapsed() > LOG_WITHIN => Waited::Failed(JoinFailure::Log(trouble.clone())),
                _ if since.elapsed() > PROOF_WITHIN => Waited::Failed(JoinFailure::NoProof),
                _ => Waited::Wait(JoinStep::SigningIn),
            },
        }
    }
}

/// A place handed to a VRChat, or that went with its start, followed until that VRChat's own log shows it there or says why
/// not: nothing is ever said to have arrived on the strength of a link written alone (2026-12-02: VRChat wrote that it ignored
/// it, and Home had said "Sent").
#[derive(Clone, Debug)]
pub(super) struct Arriving {
    pub(super) errand: Errand,
    /// The VRChat it went to; `None`: a start carried it, and it is the first VRChat to come up after `before` (on the errand's
    /// profile, where one was asked for).
    pub(super) pid: Option<u32>,
    pub(super) before: Vec<u32>,
    /// What that VRChat's log had said when it was handed over: only what comes after counts.
    pub(super) seen: orbiters_core::vrchat_log::Travels,
    pub(super) since: Instant,
    /// It went with a start: the start and a sign-in come first.
    pub(super) started: bool,
    /// Handed again once already, after VRChat ignored it.
    pub(super) again: bool,
    /// When its log first said VRChat could not make or open it: a start goes on to join it all the same (every API-made instance
    /// a start carried logged it, then joined), so it counts only once [`REFUSED_FOR`] passed without the join.
    pub(super) refused_since: Option<Instant>,
    /// VRChat opened the world's page for it (a running game that did not travel by itself): said once.
    pub(super) paged: bool,
    /// It went as an invite to oneself: the person accepts it in VRChat ([`JoinStep::AcceptInvite`]).
    pub(super) invited: bool,
    /// Home is to say it is on its way, once that VRChat's log is read (where none is, nothing could ever be told).
    pub(super) show: bool,
    /// Home says so.
    pub(super) shown: bool,
}

/// What a look at the VRChats says of an [`Arriving`].
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Arrival {
    Wait,
    /// Its log shows it there.
    There,
    /// VRChat ignored it, and is in a world now: handed again, once.
    Again(u32),
    Failed(JoinFailure),
    /// Nothing can be told (that VRChat closed, its log is not read): given up without a word.
    Unknown,
    /// The running VRChat opened the world's page and waits for the person's Join: said, and still followed.
    Page,
}

impl Arriving {
    pub(super) fn new(errand: Errand, pid: Option<u32>, before: Vec<u32>, roster: &[crate::state::VrchatRunShown]) -> Self {
        let seen = pid.and_then(|pid| roster.iter().find(|r| r.pid == pid)).map(|r| r.travels.clone()).unwrap_or_default();
        Arriving { errand, started: pid.is_none(), pid, before, seen, since: Instant::now(), again: false, refused_since: None, paged: false, invited: false, show: false, shown: false }
    }

    pub(super) fn place(&self) -> Option<String> {
        self.errand.destination.as_ref().map(|p| format!("{}:{}", p.world_id, p.instance_id))
    }

    pub(super) fn look(&mut self, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown]) -> Arrival {
        let Some(place) = self.place() else { return Arrival::Unknown };
        let within = if self.started && !self.again { STARTED_WITHIN } else { HANDED_WITHIN };
        let late = self.since.elapsed() > within;
        if self.pid.is_none() {
            let profile = self.errand.profile;
            self.pid = roster
                .iter()
                .filter(|r| !self.before.contains(&r.pid) && runs.iter().any(|run| run.0 == r.pid))
                .find(|r| profile.is_none_or(|p| r.profile_known && r.profile == p))
                .map(|r| r.pid);
        }
        let Some(pid) = self.pid else { return if late { Arrival::Unknown } else { Arrival::Wait } };
        if !runs.iter().any(|run| run.0 == pid) {
            return Arrival::Unknown;
        }
        let Some(now) = roster.iter().find(|r| r.pid == pid).map(|r| &r.travels).filter(|t| t.read) else {
            return if late { Arrival::Unknown } else { Arrival::Wait };
        };
        if now.joins > self.seen.joins && now.at.as_deref() == Some(place.as_str()) {
            return Arrival::There;
        }
        if now.refused > self.seen.refused {
            if let Some((_, words)) = now.refused_at.as_ref().filter(|(at, _)| *at == place) {
                let since = *self.refused_since.get_or_insert_with(Instant::now);
                if since.elapsed() > REFUSED_FOR {
                    return Arrival::Failed(JoinFailure::Refused(words.clone()));
                }
                return Arrival::Wait;
            }
        }
        if now.ignored > self.seen.ignored && now.ignored_at.as_deref() == Some(place.as_str()) {
            if self.again {
                return Arrival::Failed(JoinFailure::Ignored);
            }
            if !now.entered {
                return if late { Arrival::Failed(JoinFailure::Ignored) } else { Arrival::Wait };
            }
            self.again = true;
            self.seen = now.clone();
            self.since = Instant::now();
            return Arrival::Again(pid);
        }
        // A running game that did not travel by itself shows the world's page: the person's Join is what is left (owner's rule 2).
        if !self.started && !self.paged && now.world_pages > self.seen.world_pages {
            self.paged = true;
            return Arrival::Page;
        }
        // In another world than the one asked, and nothing of this place since: VRChat went there instead.
        if now.joins > self.seen.joins && now.entered {
            let other = now.name.clone().or_else(|| now.at.as_deref().and_then(|at| at.split_once(':')).map(|(world, _)| world.to_string())).unwrap_or_default();
            return Arrival::Failed(JoinFailure::WentElsewhere(other));
        }
        if late {
            return Arrival::Failed(if self.invited { JoinFailure::InviteNotAccepted } else { JoinFailure::NotArrived });
        }
        Arrival::Wait
    }
}

/// Why a place was not handed over.
pub(super) enum HandFailure {
    /// In the person's words.
    Said(Notice),
    Not(super::super::travel::GoFailure),
}

/// A private destination whose account is not known: nothing can prove a VRChat to be its own.
pub(super) fn nobodys() -> Notice {
    Notice::Error(tr("This place is private: sign in to VRChat in Settings to go there.").into())
}

/// A place of one VRChat account, pressed as another's.
pub(super) fn made_for_another() -> Notice {
    Notice::Error(tr("This place was made for another VRChat account: choose another one.").into())
}

/// The person pressed Join for a game that has gone since.
pub(super) fn no_longer_running() -> Notice {
    Notice::Error(tr("VRChat is no longer running: choose a profile and press Play to start it there.").into())
}

/// A start on `profile` just asked for where one game runs at a time: shown at once, before the next look.
pub(super) fn starting_on(machine: &mut MachineParts, profile: u32, mode: LaunchMode) {
    machine.game = Game::Starting(mode);
    machine.profiles.iter_mut().for_each(|p| p.starting = None);
    match machine.profiles.iter_mut().find(|p| p.profile == profile) {
        Some(p) => p.starting = Some(mode),
        None => {
            machine.profiles.push(orbiters_core::launcher::GameProfile { profile, starting: Some(mode), ..Default::default() });
            machine.profiles.sort_by_key(|p| p.profile);
        }
    }
}

