//! A friend row's menu, by a right press (batch 1201 C, Enzo: "Add notif on windows / macos / linux for when a friend gets
//! online. So far it's possible by asking the assistant but I also want it to be possible by right clicking on a friend on
//! the Home and Socials tab"). One menu for every list of friends: a list calls [`attach`] on its row's response, and the
//! menu is the same wherever the row is (Home's friends, the Social tab's).
//!
//! What it offers keeps an alert through the friend alerts N4N0's assistant already keeps (controller/friend_watch.rs): the
//! same list on the N4N0 page, the same system notification (Windows, macOS, Linux's where installed) and headset band.

use crate::controller::friend_watch::{self, Command};
use orbiters_core::launcher::Friend;
use orbiters_i18n::tr;
use orbiters_n4n0_core::watches::When;
use orbiters_ui::{icons, popup};

/// What a row of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    NotifyOnline,
    StopNotifyOnline,
    /// Shown dim: why nothing can be kept now.
    SignInFirst,
}

/// The menu's rows for `friend`, as the state `snap` says.
pub fn rows(snap: &crate::state::Snapshot, friend: &Friend) -> Vec<Pick> {
    if !friend_watch::can_watch(snap) {
        vec![Pick::SignInFirst]
    } else if friend_watch::watched(snap, &friend.id, When::Online) {
        vec![Pick::StopNotifyOnline]
    } else {
        vec![Pick::NotifyOnline]
    }
}

fn item(pick: &Pick) -> popup::Item<'_> {
    match pick {
        Pick::NotifyOnline => popup::Item::new(tr("Notify me when online")).icon(icons::BELL),
        Pick::StopNotifyOnline => popup::Item::new(tr("Stop notifying when online")).icon(icons::X),
        Pick::SignInFirst => popup::Item::new(tr("Notify me when online")).icon(icons::BELL).detail(tr("Sign in to VRChat first")).disabled(),
    }
}

/// What a pick asks of the service.
pub fn command(pick: Pick, friend: &Friend) -> Option<Command> {
    match pick {
        Pick::NotifyOnline => Some(Command::Watch { friend: friend.id.clone(), when: When::Online }),
        Pick::StopNotifyOnline => Some(Command::Unwatch { friend: friend.id.clone(), when: When::Online }),
        Pick::SignInFirst => None,
    }
}

/// The menu on a friend's row (`response`): opened by a right press, its pick sent at once.
pub fn attach(ui: &egui::Ui, ctl: &crate::backend::Ctl, snap: &crate::state::Snapshot, response: &egui::Response, friend: &Friend) {
    if let Some(pick) = popup::context_menu(ui, response, ("friend-menu", friend.id.as_str()), || rows(snap, friend), item) {
        if let Some(command) = command(pick, friend) {
            ctl.friend_watch(command);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Source;
    use orbiters_n4n0_core::watches::Watch;

    /// The menu offers the alert while a VRChat account is signed in, its Stop once it is kept, and says to sign in otherwise.
    #[test]
    fn a_friend_s_menu_offers_the_online_alert() {
        let friend = Friend { id: "usr_pebble".into(), name: "Pebble".into(), ..Default::default() };
        let mut snap = crate::state::Snapshot::new(Default::default());
        assert_eq!(rows(&snap, &friend), vec![Pick::SignInFirst]);
        assert_eq!(command(Pick::SignInFirst, &friend), None);
        snap.launcher.source = Source::SignedIn { user_id: "usr_me".into(), name: String::new() };
        snap.launcher.friends = vec![friend.clone()].into();
        assert_eq!(rows(&snap, &friend), vec![Pick::NotifyOnline]);
        assert_eq!(command(Pick::NotifyOnline, &friend), Some(Command::Watch { friend: "usr_pebble".into(), when: When::Online }));
        snap.friend_watch.watches = vec![Watch { id: 1, account: "usr_me".into(), friend: "usr_pebble".into(), name: "Pebble".into(), when: When::Online, every: true, made_at: 0, armed: true, fired: 0 }];
        assert_eq!(rows(&snap, &friend), vec![Pick::StopNotifyOnline]);
        assert_eq!(command(Pick::StopNotifyOnline, &friend), Some(Command::Unwatch { friend: "usr_pebble".into(), when: When::Online }));
    }
}
