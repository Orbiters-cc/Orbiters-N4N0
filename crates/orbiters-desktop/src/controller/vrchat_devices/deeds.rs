//! What was done at VRChat through this computer for the member's other ones: a list kept sealed on disk, newest first, for the
//! person to look through (My devices). It is this computer's and the account's, whatever becomes of its place among the
//! devices: one that is removed does not take its lines with it (they may be why it was), and neither this one's own removal nor
//! starting again ends it. Only leaving the devices from here does.
//!
//! A line is written before its request leaves, as not known, and settled once VRChat answered: what is cut off in the middle
//! is still there to read.

use super::*;
use crate::devices::{DeedKind, ThroughDeed};
use orbiters_core::groups::label;
use orbiters_core::vrchat_api::through::carry::Why;
use orbiters_core::vrchat_api::through::deed::Deed;
use orbiters_core::vrchat_api::through::desk::{refused, Names, What};
use orbiters_core::vrchat_api::through::Outcome;
use std::path::PathBuf;

const ENTROPY: &[u8] = b"orbiters-vrchat-deeds/1";
/// What a process of the app locks to do anything for the other computers, in the folder of these lists: one lock for this list
/// and for the ledger of the actions ([`orbiters_core::vrchat_api::through::alone`]), or two processes could have one each.
pub(in crate::controller) const LOCK: &str = "acts.lock"; // i18n: not shown (a file name)
/// Lines kept at most: of what was done in groups, and of the rest. Neither pushes the other out.
const KEPT: usize = 500;

/// The list's file, for the Orbiters account `account`.
pub(in crate::controller) fn file_of(account: &str) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let name: String = Sha256::digest(account.as_bytes())[..16].iter().map(|b| format!("{b:02x}")).collect();
    // (Tests keep it in memory, but for the list's own.)
    (!cfg!(test)).then(|| orbiters_core::paths::local_data_root().join("vrchat-devices").join(format!("deeds-{name}.bin"))) // i18n: not shown (a file name)
}

pub(in crate::controller) struct Deeds {
    file: Option<PathBuf>,
    list: Vec<ThroughDeed>,
    /// What the file holds is in `list`; before that nothing is written over it.
    read: bool,
    /// Read with the lock held ([`LOCK`]): no other process writes to it any more. Before that it is only shown.
    alone: bool,
}

impl Deeds {
    /// The list of `file`: one for all who have it, so that none writes over another's lines.
    pub(in crate::controller) fn of(file: Option<PathBuf>) -> Arc<Mutex<Deeds>> {
        static OPEN: Mutex<BTreeMap<PathBuf, Weak<Mutex<Deeds>>>> = Mutex::new(BTreeMap::new());
        let mut open = OPEN.locked();
        open.retain(|_, d| d.strong_count() > 0);
        if let Some(deeds) = file.as_ref().and_then(|f| open.get(f)).and_then(Weak::upgrade) {
            return deeds;
        }
        let mut deeds = Deeds { file: file.clone(), list: Vec::new(), read: false, alone: file.is_none() };
        deeds.look();
        let deeds = Arc::new(Mutex::new(deeds));
        if let Some(file) = file {
            open.insert(file, Arc::downgrade(&deeds));
        }
        deeds
    }

    /// Reads the file, unless it was; what is in the list already is newer.
    fn look(&mut self) {
        if std::mem::replace(&mut self.read, true) {
            return;
        }
        match self.file.as_deref().map(|f| orbiters_core::sealed::read::<Vec<ThroughDeed>>(f, ENTROPY)) {
            // (Under way when that run ended: nobody knows.)
            Some(Ok(Some(older))) => self.list.extend(older.into_iter().map(|d| ThroughDeed { under_way: false, ..d })),
            Some(Err(e)) => {
                self.read = false;
                orbiters_core::log_warn!("VRChat: the list of what was done for your other devices could not be read ({e})", e = e); // i18n: not shown (the log)
            }
            _ => {}
        }
    }

    /// This process alone writes to the list: read again the first time, for what another one wrote since it was shown.
    fn mine(&mut self) -> bool {
        if !self.alone && self.file.as_ref().is_some_and(|f| orbiters_core::vrchat_api::through::alone(&f.with_file_name(LOCK))) {
            (self.alone, self.read) = (true, false);
            self.list.clear();
        }
        self.alone
    }

    pub(in crate::controller) fn list(&self) -> &[ThroughDeed] {
        &self.list
    }

    /// The person left the devices from here.
    pub(in crate::controller) fn end(&mut self) {
        self.list.clear();
        self.read = true;
        self.keep();
    }

    /// `deed` is about to go, or came to `outcome` ([`orbiters_core::vrchat_api::through::desk::Room::did`]). One about
    /// to go that is not written down is no line, and does not go: why it is not.
    pub(super) fn told(&mut self, deed: ThroughDeed, outcome: &Outcome) -> Result<(), Why> {
        if !self.mine() {
            return Err(Why::Unwritten);
        }
        self.look();
        if !self.read {
            return Err(Why::Unread);
        }
        let at = self.list.iter().position(|d| d.line == deed.line);
        match (outcome, at) {
            (Outcome::Running, None) => {
                let (group, line) = (deed.kind.of_a_group(), deed.line.clone());
                self.list.insert(0, deed);
                if !self.keep() {
                    self.list.retain(|d| d.line != line);
                    return Err(Why::Unwritten);
                }
                if self.list.iter().filter(|d| d.kind.of_a_group() == group).count() <= KEPT {
                    return Ok(());
                }
                while self.list.iter().filter(|d| d.kind.of_a_group() == group).count() > KEPT {
                    let Some(oldest) = self.list.iter().rposition(|d| d.kind.of_a_group() == group) else { break };
                    self.list.remove(oldest);
                }
            }
            // Nothing came of it.
            (outcome, Some(at)) if refused(outcome) => drop(self.list.remove(at)),
            (_, Some(at)) if (self.list[at].sure, self.list[at].under_way) != (deed.sure, deed.under_way) => (self.list[at].sure, self.list[at].under_way) = (deed.sure, deed.under_way),
            // As it stands; or it never came as far as being sent, or the person left since.
            _ => return Ok(()),
        }
        self.keep().then_some(()).ok_or(Why::Unwritten)
    }

    fn keep(&self) -> bool {
        let Some(file) = &self.file else { return true };
        if !self.read {
            return false;
        }
        let written = if self.list.is_empty() {
            orbiters_core::sealed::remove(file).map_err(anyhow::Error::from)
        } else {
            file.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(anyhow::Error::from).and_then(|()| orbiters_core::sealed::write(file, &self.list, ENTROPY))
        };
        if let Err(e) = &written {
            orbiters_core::log_warn!("VRChat: what was done for another of your devices could not be written down ({e})", e = e); // i18n: not shown (the log)
        }
        written.is_ok()
    }
}

/// The line of what is done: its kind and what it is done to, by the name `names` or `friend` (by id) knows, else by its id.
pub(super) fn line(what: What, names: &Names, friend: impl Fn(&str) -> Option<String>) -> ThroughDeed {
    let What::Deed(deed) = what else { return ThroughDeed { at: orbiters_core::diagnostics::now_ms() / 1000, kind: DeedKind::SavedMessage, ..Default::default() } };
    let (kind, person, group, role) = match deed {
        Deed::Status { .. } | Deed::HomeWorld { .. } | Deed::Bio { .. } | Deed::Icon { .. } | Deed::BannerColour { .. } | Deed::BannerAvatar | Deed::BannerPicture { .. } => (DeedKind::Profile, None, None, None),
        Deed::Wear { .. } => (DeedKind::Avatar, None, None, None),
        Deed::FavouriteWorld { .. } | Deed::FavouriteAvatar { .. } | Deed::Unfavourite { .. } => (DeedKind::Favourites, None, None, None),
        Deed::NewInstance { .. } => (DeedKind::Instance, None, None, None),
        Deed::Invite { user, .. } => (DeedKind::Invite, Some(user), None, None),
        Deed::InviteSelf { .. } => (DeedKind::InviteSelf, None, None, None),
        Deed::RequestInvite { user, .. } => (DeedKind::RequestInvite, Some(user), None, None),
        Deed::AnswerInvite { .. } => (DeedKind::AnswerInvite, None, None, None),
        Deed::Boop { user, .. } => (DeedKind::Boop, Some(user), None, None),
        Deed::Note { user, .. } => (DeedKind::Note, Some(user), None, None),
        Deed::HideNotification { .. } => (DeedKind::Notification, None, None, None),
        Deed::JoinGroup { group } => (DeedKind::JoinGroup, None, Some(group), None),
        Deed::LeaveGroup { group } => (DeedKind::LeaveGroup, None, Some(group), None),
        Deed::GroupPicture { group, .. } => (DeedKind::GroupPicture, None, Some(group), None),
        Deed::MemberRole { group, user, role, add } => (if *add { DeedKind::RoleGiven } else { DeedKind::RoleTaken }, Some(user), Some(group), Some(role)),
        Deed::NewRole { group, .. } => (DeedKind::NewRole, None, Some(group), None),
        Deed::ChangeRole { group, role, .. } => (DeedKind::ChangeRole, None, Some(group), Some(role)),
        Deed::DeleteRole { group, role } => (DeedKind::DeleteRole, None, Some(group), Some(role)),
        Deed::NewPost { group, .. } => (DeedKind::NewPost, None, Some(group), None),
        Deed::DeletePost { group, .. } => (DeedKind::DeletePost, None, Some(group), None),
    };
    let named = |name: Option<String>, id: Option<&String>| name.map(|n| label(&n, 64)).filter(|n| !n.is_empty()).or_else(|| id.map(|id| label(id, 64))).unwrap_or_default();
    ThroughDeed {
        at: orbiters_core::diagnostics::now_ms() / 1000,
        kind,
        person: named(names.person.clone().or_else(|| person.and_then(|user| friend(user))), person),
        group: named(names.group.clone(), group),
        role: named(names.role.clone(), role),
        now: names.now.clone().unwrap_or_default(),
        manages: names.manages,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was done stays to be read: cut off in the middle and over a restart, written by two shares of this computer, and
    /// what was done in a group past any number of other lines (review S1, S5).
    #[test]
    fn the_list_outlives_a_restart_and_a_flood() {
        let dir = std::env::temp_dir().join(format!("orbiters-deeds-{}", std::process::id()));
        let file = dir.join("deeds.bin");
        let deed = |line: &str, kind: DeedKind| ThroughDeed { line: line.into(), device: "Studio".into(), kind, ..Default::default() };
        let done = Outcome::Done { status: 200, body: String::new() };
        // (What cannot be read is not written over, and not taken for a full disk.)
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, b"damaged").unwrap();
        assert_eq!(Deeds::of(Some(file.clone())).locked().told(deed("one", DeedKind::Boop), &Outcome::Running), Err(Why::Unread));
        assert_eq!(std::fs::read(&file).unwrap(), b"damaged");
        std::fs::remove_file(&file).unwrap();
        let one = Deeds::of(Some(file.clone()));
        one.locked().told(deed("role", DeedKind::RoleGiven), &Outcome::Running).unwrap();
        one.locked().told(deed("refused", DeedKind::Boop), &Outcome::Running).unwrap();
        one.locked().told(deed("refused", DeedKind::Boop), &Outcome::Done { status: 403, body: String::new() }).unwrap();
        for n in 0..KEPT + 10 {
            Deeds::of(Some(file.clone())).locked().told(deed(&n.to_string(), DeedKind::Profile), &Outcome::Running).unwrap();
        }
        one.locked().told(ThroughDeed { sure: true, ..deed("509", DeedKind::Profile) }, &done).unwrap();
        drop(one);
        let bytes = std::fs::read(&file).unwrap_or_default();
        let again = Deeds::of(Some(file.clone()));
        let kept = again.locked().list().to_vec();
        again.locked().end();
        let gone = !file.exists();
        let _ = std::fs::remove_dir_all(&dir);
        let lines: Vec<String> = (10..KEPT + 10).rev().map(|n| n.to_string()).chain(["role".to_string()]).collect();
        assert_eq!(kept.iter().map(|d| d.line.clone()).collect::<Vec<_>>(), lines);
        assert_eq!(kept.iter().filter(|d| d.sure).count(), 1, "what was not settled is not known");
        assert!(gone && !bytes.windows(6).any(|w| w == b"Studio"), "sealed, and gone once the person left");
    }

    /// Another process of the app has the lists: its lines are shown here, and nothing is done, nor written over them. Once it
    /// is over they are read again, with what it wrote since. (A lock is its handle's: one of its own is as another process.)
    #[test]
    fn the_list_of_another_process_is_shown_and_not_written_to() {
        let dir = std::env::temp_dir().join(format!("orbiters-deeds-alone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("deeds.bin");
        let deed = |line: &str| ThroughDeed { line: line.into(), device: "Studio".into(), kind: DeedKind::Boop, ..Default::default() };
        let theirs = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(LOCK)).unwrap();
        theirs.try_lock().unwrap();
        orbiters_core::sealed::write(&file, &vec![deed("first")], ENTROPY).unwrap();
        let ours = Deeds::of(Some(file.clone()));
        let lines = || ours.locked().list().iter().map(|d| d.line.clone()).collect::<Vec<_>>();
        assert_eq!(lines(), ["first"], "to be read");
        orbiters_core::sealed::write(&file, &vec![deed("second"), deed("first")], ENTROPY).unwrap();
        let written = std::fs::read(&file).unwrap();
        assert_eq!(ours.locked().told(deed("ours"), &Outcome::Running), Err(Why::Unwritten));
        assert_eq!((std::fs::read(&file).unwrap() == written, lines()), (true, vec!["first".to_string()]));
        drop(theirs);
        ours.locked().told(deed("ours"), &Outcome::Running).unwrap();
        assert_eq!(lines(), ["ours", "second", "first"]);
        drop(ours);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
