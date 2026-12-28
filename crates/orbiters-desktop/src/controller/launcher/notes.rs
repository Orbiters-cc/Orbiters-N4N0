//! The account's own notes about people (batch 1260). VRChat's friends pages carry none (`LimitedUserFriend`), so they are read apart:
//! all of them in a few pages once the list is whole, then once an hour, and put on every list that comes after. One written here shows
//! at once, goes to VRChat, and is taken back when VRChat does not take it.

use super::social::said;
use super::*;
use orbiters_core::launcher::{Friend, NOTE_MAX};

/// The notes are read again this long after a read that went well, and after one that did not.
const NOTES_FOR: Duration = Duration::from_secs(3_600);
const NOTES_AGAIN: Duration = Duration::from_secs(600);
/// A note that may not have reached VRChat: what VRChat has is read after this.
const NOTES_SOON: Duration = Duration::from_secs(60);

/// What is known of the notes of one account.
#[derive(Default)]
pub(super) struct Notes {
    /// Those of the list kept from before, until they are read.
    before: HashMap<String, String>,
    /// All of them, as last read.
    read: Option<HashMap<String, String>>,
    /// Newer than that: written here (`None` until VRChat took it), or read with someone's profile.
    latest: HashMap<String, (Option<Instant>, String)>,
    next: Option<Instant>,
}

impl Notes {
    /// Of an account whose list was kept from before.
    pub(super) fn from_kept(list: Option<&LauncherState>) -> Self {
        let before = list.into_iter().flat_map(|l| &l.friends).filter(|f| !f.note.is_empty()).map(|f| (f.id.clone(), f.note.clone())).collect();
        Notes { before, ..Self::default() }
    }

    /// Reads them again as soon as may be.
    pub(super) fn again(&mut self) {
        self.next = None;
    }

    /// `friends` with their notes. `through`: the list is another computer's, which read them itself.
    pub(super) fn fill<'a>(&self, friends: impl IntoIterator<Item = &'a mut Friend>, through: bool) {
        for f in friends {
            let note = match (self.latest.get(&f.id), &self.read) {
                (Some((_, note)), _) => note.as_str(),
                (None, _) if through => continue,
                (None, Some(read)) => read.get(&f.id).map_or("", String::as_str),
                (None, None) if f.note.is_empty() => self.before.get(&f.id).map_or("", String::as_str),
                _ => continue,
            };
            if f.note != note {
                f.note = note.to_string();
            }
        }
    }

    /// All of them, by a read that began at `began`: what was written or read since stands.
    fn all(&mut self, notes: Vec<(String, String)>, began: Instant) {
        self.read = Some(notes.into_iter().filter(|(_, n)| !n.trim().is_empty()).collect());
        self.before.clear();
        self.latest.retain(|_, (at, _)| at.is_none_or(|at| at > began));
    }
}

impl Controller {
    /// Reads the notes when it is time, once `by`'s list is whole. (In tests, where VRChat's answers are counted, only when asked.)
    pub(super) fn launcher_notes(&self, client: &Arc<ClientLock>, by: &By) {
        if !cfg!(test) {
            self.launcher_read_notes(client, by);
        }
    }

    /// Whether they were read.
    pub(in crate::controller) fn launcher_read_notes(&self, client: &Arc<ClientLock>, by: &By) -> bool {
        let whole = {
            let view = self.view();
            view.launcher.kept.is_none() && matches!(&view.launcher.source, Source::SignedIn { user_id, .. } if *user_id == by.user)
        };
        // (Through another computer the list comes with them: that one read them.)
        if !whole || client.locked().goes_through() {
            return false;
        }
        let began = Instant::now();
        let epoch = {
            let mut rt = self.launcher.locked();
            if rt.notes.next.is_some_and(|at| began < at) {
                return false;
            }
            rt.notes.next = Some(began + NOTES_AGAIN);
            rt.epoch
        };
        let read = client.detached("launcher_notes", |_| Ok(()), |c| c.user_notes());
        let mut rt = self.launcher.locked();
        // Another account, or another sign-in of it, meanwhile: they are nobody's.
        if rt.epoch != epoch {
            return false;
        }
        match read {
            Ok(notes) => {
                log_info!("friends list: {count} notes read", count = notes.len()); // i18n: not shown (a log line)
                rt.notes.all(notes, began);
                rt.notes.next = Some(began + NOTES_FOR);
            }
            Err(e) => {
                log_info!("friends list: the notes were not read ({class})", class = orbiters_core::app_log::Word(e.class())); // i18n: not shown (a log line)
                return false;
            }
        }
        self.launcher_show_notes(&rt, by);
        true
    }

    /// Puts what is known of the notes on `by`'s list and on the profile open. (`rt` stays held: no other note comes in between.)
    fn launcher_show_notes(&self, rt: &Runtime, by: &By) {
        let through = rt.through == Some(true);
        self.publish_launcher(by, |l| {
            // (Unchanged, the list is the very same one: nothing is sent to the window.)
            rt.notes.fill(l.friends.iter_mut().chain(l.profile.iter_mut().map(|p| &mut p.friend)), through);
        });
        self.change_coming(by, |coming| rt.notes.fill(&mut coming.friends, through));
    }

    /// What `id`'s own answer says of the note about them.
    pub(super) fn launcher_note_read(&self, rt: &mut Runtime, by: &By, id: &str, user: &serde_json::Value) {
        let Some(note) = user.get("note").and_then(serde_json::Value::as_str) else { return };
        // (One on its way to VRChat is newer than any answer.)
        if rt.notes.latest.get(id).is_none_or(|(at, _)| at.is_some()) {
            rt.notes.latest.insert(id.into(), (Some(Instant::now()), note.into()));
            self.launcher_show_notes(rt, by);
        }
    }

    /// Writes the account's note about `to`; empty takes it away.
    pub(super) fn launcher_set_note(&self, to: &str, note: &str, account: Option<&str>) -> Notice {
        let failed = |text: String| Notice::Failed { to: to.into(), action: SentKind::Note, text };
        let note = note.trim();
        if note.chars().count() > NOTE_MAX {
            return failed(orbiters_i18n::tr!("A note has {most} characters at most.", most = NOTE_MAX));
        }
        let (Session { client, by }, account) = match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => (session, account),
            (Err(Notice::Error(text)), _) => return failed(text),
            _ => return failed(said(changed_account())),
        };
        let before = {
            let mut rt = self.launcher.locked();
            let view = self.view();
            let shown = view.friend_of(account, to).or_else(|| view.launcher.profile.as_ref().map(|p| &p.friend).filter(|f| f.id == to)).map(|f| f.note.clone()).unwrap_or_default();
            let before = rt.notes.latest.insert(to.into(), (None, note.into())).unwrap_or((Some(Instant::now()), shown));
            self.launcher_show_notes(&rt, &by);
            before
        };
        let sent = send_as_if(&client, account, &|| true, |c| c.write_note(to, note));
        let mut rt = self.launcher.locked();
        // (Written again meanwhile: that one says how it stands.)
        if rt.notes.latest.get(to).is_none_or(|(at, n)| at.is_some() || n != note) {
            return match sent {
                Ok(()) => Notice::Sent { to: to.into(), action: SentKind::Note },
                Err(n) => failed(said(n)),
            };
        }
        match sent {
            Ok(()) => {
                rt.notes.latest.insert(to.into(), (Some(Instant::now()), note.into()));
                // What was read of them a moment ago says the note before.
                if let Some((_, _, user, _)) = rt.profiles.get_mut(to) {
                    if user.is_object() {
                        user["note"] = note.into();
                    }
                }
                Notice::Sent { to: to.into(), action: SentKind::Note }
            }
            Err(notice) => {
                // It may have arrived all the same: VRChat is asked what it has, a little later.
                rt.notes.next = Some(Instant::now() + NOTES_SOON);
                rt.notes.latest.insert(to.into(), before);
                self.launcher_show_notes(&rt, &by);
                failed(said(notice))
            }
        }
    }
}
