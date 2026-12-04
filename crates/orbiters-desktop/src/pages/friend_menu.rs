//! A friend row's menu, by a right press (batch 1201 C, Enzo: "Add notif on windows / macos / linux for when a friend gets
//! online. So far it's possible by asking the assistant but I also want it to be possible by right clicking on a friend on
//! the Home and Socials tab"). One menu for every list of friends: a list calls [`attach`] on its row's response, and the
//! menu is the same wherever the row is (Home's friends, the Social tab's).
//!
//! Round 3 (Enzo: "do 'Notify when ..' and then let the user choose a status type and / or for the status text to 'contains ..'"):
//! "Notify when…" opens the editor ([`super::friend_alerts`]); a friend with alerts also offers the Notifications list. Every
//! alert is one of N4N0's friend alerts (controller/friend_watch.rs): the same list as the assistant's, told the same way.

use crate::controller::friend_watch;
use orbiters_core::launcher::Friend;
use orbiters_i18n::tr;
use orbiters_ui::{icons, popup};

/// What a row of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The editor, for this friend.
    NotifyWhen,
    /// The Notifications list (the friend has alerts).
    Notifications,
    /// Shown dim: why nothing can be kept now.
    SignInFirst,
}

/// The menu's rows for `friend`, as the state `snap` says.
pub fn rows(snap: &crate::state::Snapshot, friend: &Friend) -> Vec<Pick> {
    if !friend_watch::can_watch(snap) {
        return vec![Pick::SignInFirst];
    }
    let mut out = vec![Pick::NotifyWhen];
    if friend_watch::watched(snap, &friend.id) > 0 {
        out.push(Pick::Notifications);
    }
    out
}

fn item(pick: &Pick) -> popup::Item<'_> {
    match pick {
        Pick::NotifyWhen => popup::Item::new(tr("Notify when…")).icon(icons::BELL),
        Pick::Notifications => popup::Item::new(tr("Notifications")).icon(icons::BELL),
        Pick::SignInFirst => popup::Item::new(tr("Notify when…")).icon(icons::BELL).detail(tr("Sign in to VRChat first")).disabled(),
    }
}

/// The menu on a friend's row (`response`): opened by a right press; its pick opens the editor or the list there.
pub fn attach(ui: &egui::Ui, _ctl: &crate::backend::Ctl, snap: &crate::state::Snapshot, response: &egui::Response, friend: &Friend) {
    if let Some(pick) = popup::context_menu(ui, response, ("friend-menu", friend.id.as_str()), || rows(snap, friend), item) {
        let at = ui.ctx().input(|i| i.pointer.interact_pos()).unwrap_or(response.rect.center());
        match pick {
            Pick::NotifyWhen => super::friend_alerts::open_editor(ui.ctx(), friend, at),
            Pick::Notifications => super::friend_alerts::open_list(ui.ctx(), egui::Rect::from_center_size(at, egui::vec2(2.0, 2.0))),
            Pick::SignInFirst => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Source;
    use orbiters_n4n0_core::watches::{Watch, When};

    /// The menu offers "Notify when…" while a VRChat account's list shows, the Notifications list too once the friend has alerts,
    /// and says to sign in otherwise.
    #[test]
    fn a_friend_s_menu_offers_notify_when() {
        let friend = Friend { id: "usr_pebble".into(), name: "Pebble".into(), ..Default::default() };
        let mut snap = crate::state::Snapshot::new(Default::default());
        assert_eq!(rows(&snap, &friend), vec![Pick::SignInFirst]);
        snap.launcher.source = Source::SignedIn { user_id: "usr_me".into(), name: String::new() };
        snap.launcher.friends = vec![friend.clone()].into();
        assert_eq!(rows(&snap, &friend), vec![Pick::NotifyWhen]);
        snap.friend_watch.watches = vec![Watch { id: 1, account: "usr_me".into(), friend: "usr_pebble".into(), name: "Pebble".into(), when: When::Online, every: true, made_at: 0, armed: true, fired: 0, contains: None, on: false }];
        assert_eq!(rows(&snap, &friend), vec![Pick::NotifyWhen, Pick::Notifications], "an alert switched off still lists");
        assert_eq!(friend_watch::pending(&snap), 0, "off: not counted on the bell");
    }
}
