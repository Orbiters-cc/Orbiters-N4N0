//! What was done at VRChat through this computer for the member's other ones: a list kept sealed on disk, newest first, for the
//! person to look through (My devices). A computer that is removed does not take its lines with it: they may be why it was.
//! Leaving the devices from here, or starting again among them, ends the list.

use super::*;
use crate::devices::{DeedKind, ThroughDeed};
use orbiters_core::vrchat_api::through::deed::Deed;
use orbiters_core::vrchat_api::through::desk::Names;
use std::path::PathBuf;

const ENTROPY: &[u8] = b"orbiters-vrchat-deeds/1";
/// Lines kept at most.
const KEPT: usize = 500;

/// One writer at a time, whichever share of this process it is.
static WRITES: Mutex<()> = Mutex::new(());

fn file_of(key: &StoreKey) -> Option<PathBuf> {
    // (Tests keep it in memory, but for the list's own.)
    (!cfg!(test)).then(|| mark_dirs(key)[0].join("deeds.bin"))
}

/// This computer starts again among the member's devices, with another key.
pub(in crate::controller) fn forget(account: &str, me: &DeviceId, genesis: Option<[u8; 32]>) {
    remove(file_of(&StoreKey::of(account, me, genesis)));
}

fn remove(file: Option<PathBuf>) {
    let Some(file) = file else { return };
    let _one = WRITES.locked();
    if let Err(e) = orbiters_core::sealed::remove(&file) {
        orbiters_core::log_warn!("VRChat: the list of what was done for your other devices could not be removed ({e})", e = e); // i18n: not shown (the log)
    }
}

pub(super) struct Deeds {
    file: Option<PathBuf>,
    list: Vec<ThroughDeed>,
}

impl Deeds {
    pub(super) fn of(key: &StoreKey) -> Deeds {
        Deeds::open(file_of(key))
    }

    fn open(file: Option<PathBuf>) -> Deeds {
        let list = file.as_deref().and_then(|f| orbiters_core::sealed::read(f, ENTROPY).ok().flatten()).unwrap_or_default();
        Deeds { file, list }
    }

    pub(super) fn list(&self) -> &[ThroughDeed] {
        &self.list
    }

    /// This computer left the member's devices: nothing is written any more either.
    pub(super) fn end(&mut self) {
        self.list.clear();
        remove(self.file.take());
    }

    pub(super) fn add(&mut self, deed: ThroughDeed) {
        let _one = WRITES.locked();
        // Another share of this computer may have written since.
        if let Some(list) = self.file.as_deref().and_then(|f| orbiters_core::sealed::read(f, ENTROPY).ok().flatten()) {
            self.list = list;
        }
        self.list.insert(0, deed);
        self.list.truncate(KEPT);
        let Some(file) = &self.file else { return };
        let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(anyhow::Error::from).and_then(|()| orbiters_core::sealed::write(file, &self.list, ENTROPY));
        if let Err(e) = written {
            orbiters_core::log_warn!("VRChat: what was done for another of your devices could not be written down ({e})", e = e); // i18n: not shown (the log)
        }
    }
}

/// The line of `deed`: its kind and what it was done to, by name where `names` or `friend` (by id) knows it.
pub(super) fn line(deed: &Deed, names: &Names, friend: impl Fn(&str) -> Option<String>, device: String, sure: bool) -> ThroughDeed {
    let (kind, person) = match deed {
        Deed::Status { .. } | Deed::HomeWorld { .. } | Deed::Bio { .. } | Deed::Icon { .. } | Deed::BannerColour { .. } | Deed::BannerAvatar | Deed::BannerPicture { .. } => (DeedKind::Profile, None),
        Deed::Wear { .. } => (DeedKind::Avatar, None),
        Deed::FavouriteWorld { .. } | Deed::FavouriteAvatar { .. } | Deed::Unfavourite { .. } => (DeedKind::Favourites, None),
        Deed::NewInstance { .. } => (DeedKind::Instance, None),
        Deed::Invite { user, .. } => (DeedKind::Invite, Some(user)),
        Deed::InviteSelf { .. } => (DeedKind::InviteSelf, None),
        Deed::RequestInvite { user, .. } => (DeedKind::RequestInvite, Some(user)),
        Deed::AnswerInvite { .. } => (DeedKind::AnswerInvite, None),
        Deed::Boop { user, .. } => (DeedKind::Boop, Some(user)),
        Deed::HideNotification { .. } => (DeedKind::Notification, None),
        Deed::JoinGroup { .. } => (DeedKind::JoinGroup, None),
        Deed::LeaveGroup { .. } => (DeedKind::LeaveGroup, None),
        Deed::GroupPicture { .. } => (DeedKind::GroupPicture, None),
        Deed::MemberRole { user, add: true, .. } => (DeedKind::RoleGiven, Some(user)),
        Deed::MemberRole { user, .. } => (DeedKind::RoleTaken, Some(user)),
        Deed::NewRole { .. } => (DeedKind::NewRole, None),
        Deed::ChangeRole { .. } => (DeedKind::ChangeRole, None),
        Deed::DeleteRole { .. } => (DeedKind::DeleteRole, None),
        Deed::NewPost { .. } => (DeedKind::NewPost, None),
        Deed::DeletePost { .. } => (DeedKind::DeletePost, None),
    };
    let person = names.person.clone().or_else(|| person.and_then(|user| friend(user))).unwrap_or_default();
    ThroughDeed { at: orbiters_core::diagnostics::now_ms() / 1000, device, kind, person, group: names.group.clone().unwrap_or_default(), role: names.role.clone().unwrap_or_default(), sure }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was done stays to be read: over a restart, past two hundred, and written by two shares of this computer.
    #[test]
    fn the_list_outlives_a_restart_and_a_second_writer() {
        let dir = std::env::temp_dir().join(format!("orbiters-deeds-{}", std::process::id()));
        let file = dir.join("deeds.bin");
        let deed = |n: u64| ThroughDeed { at: n, device: "Studio".into(), ..Default::default() };
        let (mut one, mut other) = (Deeds::open(Some(file.clone())), Deeds::open(Some(file.clone())));
        for n in 0..KEPT as u64 + 10 {
            if n % 2 == 0 { one.add(deed(n)) } else { other.add(deed(n)) }
        }
        let kept: Vec<u64> = Deeds::open(Some(file.clone())).list().iter().map(|d| d.at).collect();
        let bytes = std::fs::read(&file).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept, (10..KEPT as u64 + 10).rev().collect::<Vec<_>>());
        assert!(!bytes.windows(6).any(|w| w == b"Studio"), "sealed");
    }
}
