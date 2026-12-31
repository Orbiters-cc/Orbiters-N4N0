//! A switch of avatar that did not go (batch 1316, "show a warning when an avatar switch failed"): the card the avatar gun has for
//! such things ([`CardKind::NotWorn`]) names the avatar, why it could not be put on, and what is worn now, wherever the switch was
//! asked for and whatever shows since: the window on any page, the band in a headset, the corner of VRChat's window. With the window
//! closed and no game to show it over, the system's notification says it.
//!
//! What decides that it failed is what puts the avatar before it back (`public_avatars.rs`): refused at the press (nobody signed in,
//! another account plays…), VRChat's answer, or the game that did not name the avatar: asked twice for it (VRChat's API, then OSC, 8 s
//! each), then, where VRChat's API had said yes, waited for up to 45 s from the press (`avatar_comes_late`), for it may be downloading.
//! One the game names later still was put on after all: the card goes, and nothing says it failed.

use super::avatar_gun::{Card, CardKind, Helps, Hint, NotWorn, CARDS};
use super::{Controller, NoticeKind, Shared};
use crate::parts::public_avatars::{worn_now, EquipState, Why};
use crate::state::Snapshot;
use orbiters_core::locks::*;
use std::sync::atomic::Ordering;

/// How long the card stays: three lines to read, and its button.
const FOR_MS: u64 = 20_000;

/// The warning up now, if it is one of these.
fn up(s: &Snapshot) -> bool {
    s.avatar_gun.card.as_ref().is_some_and(|c| matches!(c.kind, CardKind::NotWorn(_)))
}

/// Another press: what is said of the one before it goes.
pub(super) fn taken_back(s: &mut Snapshot) -> bool {
    let up = up(s);
    if up {
        s.avatar_gun.card = None;
    }
    up
}

/// `avatar` is worn (`now`: in the game, or by the account with the game closed): the press that was given up came late, and nothing
/// says it failed any more.
pub(super) fn came_after_all(s: &mut Snapshot, avatar: &str, now: EquipState) -> bool {
    if !s.public_avatars.equip.as_ref().is_some_and(|e| e.id == avatar && matches!(e.state, EquipState::Failed(_))) {
        return false;
    }
    log_info!("public avatars: put on after all"); // i18n: not shown (a log's line)
    if let Some(e) = s.public_avatars.equip.as_mut() {
        e.state = now;
    }
    taken_back(s);
    true
}

/// What helps where `why` stopped it.
fn helps(why: &Why) -> Option<Helps> {
    match why {
        why if why.signs_in() => Some(Helps::SignIn),
        Why::Gated | Why::Elsewhere | Why::NotPublic | Why::NotAllowed | Why::NoPcBuild => None,
        _ => Some(Helps::TryAgain),
    }
}

enum Said {
    Card,
    /// The hit player is being asked something: that stays.
    Beside,
    Past,
}

impl Controller {
    /// The press `serial` has ended: where it failed and is still the last one, the person is told.
    pub(super) fn not_worn_said(&self, serial: u64) {
        let snap = self.view();
        let failed = |s: &Snapshot| s.public_avatars.equip.as_ref().is_some_and(|e| e.serial == serial && matches!(e.state, EquipState::Failed(_)));
        let Some(e) = snap.public_avatars.equip.as_ref().filter(|_| failed(&snap)) else { return };
        let EquipState::Failed(why) = &e.state else { return };
        let worn = worn_now(&snap);
        if worn == Some(e.id.as_str()) {
            return;
        }
        let known = |id: &str| if cfg!(test) { None } else { orbiters_core::avatar_history::fact_of(id) };
        let before = e.previous.as_ref().filter(|p| Some(p.id.as_str()) == worn).map(|p| p.name.trim().to_string()).filter(|n| !n.is_empty());
        let now = super::unix_ms();
        let card = Card {
            id: CARDS.fetch_add(1, Ordering::Relaxed),
            kind: CardKind::NotWorn(NotWorn { why: why.says_short(), worn: before.or_else(|| known(worn?).map(|f| f.name)).unwrap_or_default(), helps: helps(why) }),
            from: String::new(),
            avatar_id: e.id.clone(),
            avatar: e.name.trim().to_string(),
            thumbnail: known(&e.id).map(|f| f.picture).unwrap_or_default(),
            until_ms: now + FOR_MS,
            for_ms: FOR_MS,
            hint: Hint::None,
        };
        let CardKind::NotWorn(words) = &card.kind else { return };
        let whole = format!("{}\n{}", words.why, words.still());
        // Nobody looks: no window, no game with the menus over it.
        let window = self.subscribers.locked().iter().any(|m| m.shows_notices() && !m.closed());
        if !window && !snap.vrchat.running && crate::system_notice::told("avatar not put on", &card.title(), &whole) { // i18n: not shown (the log)
            return;
        }
        let mut said = Said::Past;
        self.update_if(|s| {
            if !failed(s) {
                return false;
            }
            said = if s.avatar_gun.card.as_ref().is_some_and(|c| c.up(now)) && !up(s) { Said::Beside } else { Said::Card };
            if matches!(said, Said::Card) {
                s.avatar_gun.card = Some(card.clone());
            }
            matches!(said, Said::Card)
        });
        if matches!(said, Said::Beside) {
            self.notify(NoticeKind::Warning, format!("{}\n{whole}", card.title()));
        }
    }

    /// The card's button: the same avatar again (an Undo as an Undo), or the window where one signs in to VRChat.
    pub(super) fn not_worn_pressed(self: &Shared, card: &Card, helps: Option<Helps>) {
        match helps {
            Some(Helps::TryAgain) => {
                let undo_of = self.view().public_avatars.equip.as_ref().filter(|e| e.id == card.avatar_id).and_then(|e| e.undo_of.clone());
                self.public_avatar_equip(card.avatar_id.clone(), card.avatar.clone(), undo_of);
            }
            Some(Helps::SignIn) => {
                if super::assistant::show_page("vrchat-account").is_err() { // i18n: not shown (a page's name for the app)
                    log_info!("public avatars: the window did not open for signing in"); // i18n: not shown (a log's line)
                }
            }
            None => {}
        }
    }
}
