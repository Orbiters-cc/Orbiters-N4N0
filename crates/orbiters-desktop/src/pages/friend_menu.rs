//! A friend row's menu, by a right press (batch 1201 C, Enzo: "Add notif on windows / macos / linux for when a friend gets
//! online. So far it's possible by asking the assistant but I also want it to be possible by right clicking on a friend on
//! the Home and Socials tab"). One menu for every list of friends: a list calls [`attach`] on its row's response, and the
//! menu is the same wherever the row is (Home's friends, the Social tab's).
//!
//! Round 3 (Enzo: "do 'Notify when ..' and then let the user choose a status type and / or for the status text to 'contains ..'"):
//! "Notify when…" opens the editor ([`super::friend_alerts`]); a friend with alerts also offers the Notifications list. Every
//! alert is one of N4N0's friend alerts (controller/friend_watch.rs): the same list as the assistant's, told the same way.
//!
//! Batch 1205: every friend's menu copies their link, name and ID ([`super::copy_menu`]); a service account (Orbiters',
//! Furality's) is offered no alert.

use super::copy_menu;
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
    /// The Auto-Accept requests dialog, this friend chosen (batch 1215).
    AutoAccept,
    /// The choice of every boop the account can send (batch 1215).
    Boop,
    /// The account's own note about them (batch 1260); whether there is one.
    Note(bool),
    /// Their link, name or ID to the clipboard.
    Copy(super::copy_menu::Copy),
}

/// The menu's rows for `friend`, as the state `snap` says.
pub fn rows(snap: &crate::state::Snapshot, friend: &Friend) -> Vec<Pick> {
    let mut out = Vec::new();
    if orbiters_core::service_accounts::is_service(&friend.id) {
        // An organisation's or a bot's account raises no alert (batch 1205).
    } else if !friend_watch::can_watch(snap) {
        out.push(Pick::SignInFirst);
    } else {
        out.push(Pick::NotifyWhen);
        if friend_watch::watched(snap, &friend.id) > 0 {
            out.push(Pick::Notifications);
        }
        out.push(Pick::AutoAccept);
        if !snap.launcher.elsewhere {
            out.push(Pick::Boop);
            out.push(Pick::Note(!friend.note.trim().is_empty()));
        }
    }
    out.extend(copy_menu::picks(&target(friend)).into_iter().map(Pick::Copy));
    out
}

fn target(friend: &Friend) -> copy_menu::Target {
    copy_menu::Target::user(&friend.id, &friend.name)
}

fn item<'a>(friend: &Friend, pick: &'a Pick) -> popup::Item<'a> {
    match pick {
        Pick::NotifyWhen => popup::Item::new(tr("Notify when…")).icon(icons::BELL),
        Pick::Notifications => popup::Item::new(tr("Notifications")).icon(icons::BELL),
        Pick::SignInFirst => popup::Item::new(tr("Notify when…")).icon(icons::BELL).detail(tr("Sign in to VRChat first")).disabled(),
        Pick::AutoAccept => popup::Item::new(tr("Auto-Accept requests…")).icon(icons::USER_PLUS),
        Pick::Boop => popup::Item::new(tr("Boop…")).icon(icons::HAND_WAVING),
        Pick::Note(true) => popup::Item::new(tr("Edit your note…")).icon(icons::NOTE),
        Pick::Note(false) => popup::Item::new(tr("Add a note…")).icon(icons::NOTE),
        Pick::Copy(what) => copy_menu::item(&target(friend), *what),
    }
}

/// The menu on a friend's row (`response`): opened by a right press; its pick opens the editor or the list there.
pub fn attach(ui: &egui::Ui, _ctl: &crate::backend::Ctl, snap: &crate::state::Snapshot, response: &egui::Response, friend: &Friend) {
    if let Some(pick) = popup::context_menu(ui, response, ("friend-menu", friend.id.as_str()), || rows(snap, friend), |p| item(friend, p)) {
        let at = ui.ctx().input(|i| i.pointer.interact_pos()).unwrap_or(response.rect.center());
        run(ui.ctx(), friend, pick, at);
    }
}

/// The same menu under a round "…" in `rect` (their profile).
pub fn button(ui: &mut egui::Ui, snap: &crate::state::Snapshot, id_salt: impl egui::AsIdSalt, rect: egui::Rect, friend: &Friend) {
    let picks = rows(snap, friend);
    let items: Vec<popup::Item<'_>> = picks.iter().map(|p| item(friend, p)).collect();
    if let Some(i) = popup::menu_button(ui, id_salt, rect, icons::DOTS_THREE, tr("More"), &items) {
        run(ui.ctx(), friend, picks[i], rect.left_bottom());
    }
}

/// Does what was picked, its editor or list at `at`.
fn run(ctx: &egui::Context, friend: &Friend, pick: Pick, at: egui::Pos2) {
    match pick {
        Pick::NotifyWhen => super::friend_alerts::open_editor(ctx, friend, at),
        Pick::Notifications => super::friend_alerts::open_list(ctx, egui::Rect::from_center_size(at, egui::vec2(2.0, 2.0))),
        Pick::SignInFirst => {}
        Pick::AutoAccept => super::auto_accept::open_for(ctx, friend, egui::Rect::from_center_size(at, egui::vec2(2.0, 2.0))),
        Pick::Boop => super::boop_picker::open(ctx, friend, at),
        Pick::Note(_) => super::friend_note::open(ctx, &friend.id, &friend.name, &friend.note, at),
        Pick::Copy(what) => copy_menu::copy(ctx, &target(friend), what),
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
        use crate::pages::copy_menu::Copy;
        let copies = [Pick::Copy(Copy::Link), Pick::Copy(Copy::Name), Pick::Copy(Copy::Id)];
        let with = |first: &[Pick]| first.iter().copied().chain(copies).collect::<Vec<_>>();
        let friend = Friend { id: "usr_pebble".into(), name: "Pebble".into(), ..Default::default() };
        let mut snap = crate::state::Snapshot::new(Default::default());
        assert_eq!(rows(&snap, &friend), with(&[Pick::SignInFirst]));
        snap.launcher.source = Source::SignedIn { user_id: "usr_me".into(), name: String::new() };
        snap.launcher.friends = vec![friend.clone()];
        assert_eq!(rows(&snap, &friend), with(&[Pick::NotifyWhen, Pick::AutoAccept, Pick::Boop, Pick::Note(false)]));
        let noted = Friend { note: "met at a meetup".into(), ..friend.clone() };
        assert_eq!(rows(&snap, &noted), with(&[Pick::NotifyWhen, Pick::AutoAccept, Pick::Boop, Pick::Note(true)]));
        snap.friend_watch.watches = vec![Watch { by: Default::default(), id: 1, account: "usr_me".into(), friend: "usr_pebble".into(), name: "Pebble".into(), when: When::Online, every: true, made_at: 0, armed: true, fired: 0, contains: None, on: false }];
        assert_eq!(rows(&snap, &friend), with(&[Pick::NotifyWhen, Pick::Notifications, Pick::AutoAccept, Pick::Boop, Pick::Note(false)]), "an alert switched off still lists");
        assert_eq!(friend_watch::pending(&snap), 0, "off: not counted on the bell");
        // A service account (batch 1205): copied like anyone, never watched.
        let bot = Friend { id: orbiters_core::service_accounts::BUILT_IN[0].0.into(), name: "Orbiters".into(), ..Default::default() };
        assert_eq!(rows(&snap, &bot), copies.to_vec());
    }
}
