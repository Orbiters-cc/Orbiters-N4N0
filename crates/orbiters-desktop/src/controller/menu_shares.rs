//! N4N0's menu sharing 3D captures (contracts `Docs/n4n0.md`, Menu, from screen version 12), in the tray service: the
//! computer's captures listed for History, the last one the desktop made, and the shares menus asked, handed to N4N0
//! ([`orbiters_n4n0::N4n0::set_captures`]) whenever where they stand changes (looked at once a second). A share is a
//! Photos & captures job ([`super::shares`]: the same upload records, preparation and server calls); one asked before
//! the capture's 3D view is made waits here, and its reconstruction is queued when nothing makes it. A photo goes the same way from the
//! overlay's gallery ([`orbiters_n4n0_core::menu::Menu::share_item`]): it waits for nothing and is in no list.

use orbiters_core::locks::*;
use super::shares::{self, Entry, Local, Operation, Outcome, Request};
use super::Shared;
use crate::state::{CaptureState, Snapshot};
use orbiters_core::account::Server;
use orbiters_i18n::{english_of, fill, language, tr_latin, Language};
use orbiters_n4n0_core::captures::{CapturePhase, CaptureRow, CapturesView, Friend, ShareAsk, Sharing, HISTORY_MAX, RECIPIENTS_MAX};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A share waiting for its capture's 3D view gives up once nothing has made nor queued it for this long.
const WAIT_UNQUEUED: Duration = Duration::from_secs(15);
/// A job just started shows as on its way until the snapshots have it.
const JOB_SHOWS: Duration = Duration::from_secs(10);

/// Where an ask stands, for [`super::explorer`].
#[derive(Clone, Debug, PartialEq)]
pub(super) enum AskState {
    Waiting,
    Job(String),
    Failed(String),
}

/// What a menu asked for a capture.
#[derive(Clone, Debug)]
enum Asked {
    /// Its 3D view first, since `since`.
    /// For the Orbiters identity that asked (its epoch): nobody else's.
    Waiting { entry: Box<Entry>, ask: ShareAsk, since: Instant, epoch: u64 },
    /// A Photos & captures job (its id), started at `since`.
    Job { id: String, ask: ShareAsk, since: Instant },
    /// It could not go: why.
    Failed(String),
}

#[derive(Default)]
pub(super) struct MenuShares {
    /// History's captures as last listed (newest first), whether they were, and why there are none.
    listed: Vec<Entry>,
    listed_once: bool,
    note: String,
    /// The last capture made: its folder, and its row as its manifest and content say (read again while they are not
    /// there yet).
    latest: Option<(PathBuf, CaptureRow)>,
    /// What was last shared of what History does not list: a photo, an older capture.
    apart: Option<CaptureRow>,
    /// What menus asked, by the capture's folder name (a photo's file name).
    asked: HashMap<String, Asked>,
    /// Captures whose 3D view was made since they were listed, by folder name, and the reconstruction running at the
    /// last look.
    made: HashSet<String>,
    running: Option<PathBuf>,
    /// Those another computer was making then.
    away: Vec<PathBuf>,
    /// What N4N0 was handed last.
    sent: Option<CapturesView>,
}

/// A capture's folder name: what names it however its path is written (the worker's, the listing's).
fn folder(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn folder_of(key: &str) -> String {
    folder(Path::new(key))
}

/// The server Photos & captures shares with: the environment the settings name.
fn server(development: bool) -> Server {
    if development {
        Server::Development
    } else {
        Server::Production
    }
}

/// The photo whose file is `key`, of those listed.
fn photo_of(entries: &[Entry], key: &str) -> Option<Entry> {
    entries.iter().find(|e| matches!(&e.local, Some(Local::Picture(path)) if path == Path::new(key))).cloned()
}

/// History's row for a capture as Photos & captures lists it (where its 3D view and shares stand comes after).
fn listed_row(entry: &Entry) -> CaptureRow {
    let remote = entry.remote.as_ref();
    let reasons = if entry.content.explicit_reasons.is_empty() {
        remote.map(|i| i.explicit_reasons.clone()).unwrap_or_default()
    } else {
        entry.content.explicit_reasons.clone()
    };
    CaptureRow {
        key: entry.key.clone(),
        world: entry.world_name.clone(),
        taken: entry.taken,
        phase: if entry.ready { CapturePhase::Ready } else { CapturePhase::NoView },
        explicit: entry.content.explicit || remote.is_some_and(|i| i.explicit),
        explicit_reasons: reasons,
        public: remote.is_some_and(|i| i.public),
        people: remote.map_or(0, |i| i.grants.len() as u32),
        sharing: Sharing::Idle,
    }
}

/// The last capture's row from its folder: its manifest's world and time (the world VRChat is in until the manifest
/// says), its content evidence, whether its 3D view is made.
fn latest_row(dir: &Path, key: String, snap: &Snapshot) -> CaptureRow {
    let manifest = orbiters_core::bundle::read_manifest(dir).ok();
    let world = manifest.as_ref().and_then(|m| m.world.as_ref()).and_then(|w| w.name.clone()).or_else(|| snap.vrchat.world.world_name.clone());
    let taken = manifest.as_ref().map(|m| shares::unix(&m.created_utc)).filter(|&t| t > 0).unwrap_or_else(|| orbiters_n4n0::unix_ms() / 1000);
    let content = orbiters_core::explicit::Content::read(dir);
    let ready = orbiters_core::reconstruction::read_report(dir).is_some();
    CaptureRow {
        key,
        world: world.unwrap_or_default(),
        taken,
        phase: if ready { CapturePhase::Ready } else { CapturePhase::NoView },
        explicit: content.explicit,
        explicit_reasons: content.explicit_reasons,
        ..Default::default()
    }
}

impl MenuShares {
    /// Where capture `row`'s 3D view and its shares stand now.
    fn live(&self, row: &mut CaptureRow, snap: &Snapshot) {
        let name = folder_of(&row.key);
        let is = |p: &Path| folder(p) == name;
        if snap.capture.session_dir.as_deref().is_some_and(is) {
            match snap.capture.state {
                CaptureState::Starting | CaptureState::Recording | CaptureState::Paused | CaptureState::Importing => row.phase = CapturePhase::Recording,
                CaptureState::Stopping => row.phase = CapturePhase::Saving,
                CaptureState::Idle => {}
            }
        }
        if !matches!(row.phase, CapturePhase::Recording | CapturePhase::Saving) {
            if let Some(job) = snap.reconstruction.as_ref().filter(|j| is(&j.session_dir)) {
                let percent = (crate::state::overall_progress(job) * 100.0).clamp(0.0, 99.0) as u8;
                row.phase = if job.paused { CapturePhase::Paused { percent } } else { CapturePhase::Making { percent } };
            } else if snap.reconstruct_queue.iter().any(|d| is(d)) {
                row.phase = CapturePhase::Waiting;
            } else if let Some(away) = snap.away(Path::new(&row.key)) {
                row.phase = CapturePhase::Making { percent: (away.fraction * 100.0).clamp(0.0, 99.0) as u8 };
            } else if self.made.contains(&name) {
                row.phase = CapturePhase::Ready;
            }
        }
        row.sharing = match self.asked.get(&name) {
            None => Sharing::Idle,
            Some(Asked::Failed(message)) => Sharing::Failed { message: message.clone() },
            Some(Asked::Waiting { ask, .. }) => Sharing::Waiting { public: ask.public, people: ask.recipients.len() as u32 },
            Some(Asked::Job { id, ask, since }) => {
                let job = snap.capture_shares.iter().find(|j| &j.id == id);
                let people = ask.recipients.len() as u32;
                match job.map(|j| j.outcome.as_ref()) {
                    // Not in this snapshot yet.
                    None if since.elapsed() < JOB_SHOWS => Sharing::Busy { public: ask.public, people },
                    // Gone from the jobs kept: its row says what the listing knows.
                    None => Sharing::Idle,
                    Some(None) => Sharing::Busy { public: ask.public, people },
                    Some(Some(Outcome::Shared(orbiters_core::shares::Shared::Item { item, .. }))) => {
                        Sharing::Done { public: item.public, people: item.grants.len() as u32 }
                    }
                    Some(Some(Outcome::Shared(orbiters_core::shares::Shared::Request { .. }))) => Sharing::Done { public: ask.public, people },
                    Some(Some(Outcome::Failed { explicit: true, .. })) => Sharing::Explicit,
                    Some(Some(Outcome::Failed { message, .. })) => Sharing::Failed { message: on_screen(message) },
                    Some(Some(_)) => Sharing::Idle,
                }
            }
        };
        // The server said it is explicit: sharing it publicly asks first from now on.
        if row.sharing == Sharing::Explicit {
            row.explicit = true;
        }
    }

    /// The captures as N4N0's menus show them now.
    fn view(&self, snap: &Snapshot) -> CapturesView {
        let latest = self.latest.as_ref().map(|(_, row)| {
            let mut row = row.clone();
            self.live(&mut row, snap);
            row
        });
        let history = self
            .listed
            .iter()
            .map(|entry| {
                let mut row = listed_row(entry);
                self.live(&mut row, snap);
                row
            })
            .collect();
        let apart = self.apart.clone().map(|mut row| {
            self.live(&mut row, snap);
            row
        });
        CapturesView { latest, history, listed: self.listed_once, note: self.note.clone(), apart }
    }

    /// History's captures from Photos & captures' listing: the sessions, newest first.
    fn list(&mut self, entries: Vec<Entry>) {
        let mut sessions: Vec<Entry> = entries.into_iter().filter(|e| matches!(e.local, Some(Local::Session(_)))).collect();
        sessions.truncate(HISTORY_MAX);
        self.note = if sessions.is_empty() { tr_latin("None on this computer yet: take a 3D picture").into() } else { String::new() };
        self.listed = sessions;
        self.listed_once = true;
    }
}

impl super::Controller {
    /// Once a second (N4N0's watch) and after a menu asked something: the last capture made, the 3D views made since,
    /// the waiting shares whose view is there (they go now) or that nothing makes; N4N0 is handed the captures when
    /// where they stand changed.
    ///
    /// Whether a share waits for its 3D view, so the next look is soon.
    pub(super) fn menu_captures_tick(self: &Shared) -> bool {
        let snap = self.view();
        let mut m = self.menu_shares.locked();
        let m = &mut *m;
        let latest = snap.capture.session_dir.clone();
        let known = m.latest.as_ref().map(|(dir, row)| (dir.clone(), row.world.is_empty()));
        match (latest, known) {
            (Some(dir), Some((was, unnamed))) if dir == was && !unnamed => {}
            (Some(dir), _) => {
                // Named as History names it (the sessions folder and the session's name), so both rows are the same capture.
                let key = snap.settings.sessions_dir.join(folder(&dir)).to_string_lossy().into_owned();
                m.latest = Some((dir.clone(), latest_row(&dir, key, &snap)));
            }
            (None, _) => m.latest = None,
        }
        // A reconstruction that ended made its capture's 3D view (when it left its report).
        let running = snap.reconstruction.as_ref().map(|j| j.session_dir.clone());
        if m.running != running {
            if let Some(done) = m.running.take() {
                if orbiters_core::reconstruction::read_report(&done).is_some() {
                    m.made.insert(folder(&done));
                }
            }
            m.running = running;
        }
        let away = snap.made_away();
        if m.away != away {
            for done in std::mem::replace(&mut m.away, away) {
                if !m.away.contains(&done) && orbiters_core::reconstruction::read_report(&done).is_some() {
                    m.made.insert(folder(&done));
                }
            }
        }
        // Shares waiting for a 3D view: they go once it is made, and give up when nothing makes it.
        let mut go = Vec::new();
        // Another member signed in since: what the one before asked is not shared as them.
        let now = self.identity_epoch();
        m.asked.retain(|_, asked| !matches!(asked, Asked::Waiting { epoch, .. } if *epoch != now));
        for (name, asked) in m.asked.iter_mut() {
            let Asked::Waiting { entry, ask, since, .. } = asked else { continue };
            let made = m.made.contains(name) || entry.local.as_ref().is_some_and(|l| orbiters_core::reconstruction::read_report(l.path()).is_some());
            let busy = snap.making(Path::new(name)) || entry.local.as_ref().is_some_and(|l| self.moves.locked().contains_key(l.path()));
            if made {
                let mut entry = (**entry).clone();
                entry.ready = true;
                go.push((name.clone(), entry, ask.clone()));
            } else if busy {
                *since = Instant::now();
            } else if since.elapsed() > WAIT_UNQUEUED {
                *asked = Asked::Failed(tr_latin("Its 3D view could not be made: reconstruct it in Photos & captures").into());
            }
        }
        for (name, entry, ask) in go {
            m.asked.insert(name, self.menu_share_job(entry, ask, snap.settings.development, now));
        }
        let view = m.view(&snap);
        if m.sent.as_ref() != Some(&view) {
            m.sent = Some(view.clone());
            // Handed over under the lock, so a newer view never goes before an older one.
            self.n4n0.set_captures(view);
        }
        // (A job not in a snapshot yet shows as busy for a time.)
        m.asked.values().any(|asked| match asked {
            Asked::Waiting { .. } => true,
            Asked::Job { since, .. } => since.elapsed() < JOB_SHOWS + std::time::Duration::from_secs(1),
            Asked::Failed(_) => false,
        })
    }

    /// Lists the computer's captures again for History (a menu opened it), as Photos & captures lists them.
    pub(super) fn menu_captures_list(self: &Shared) {
        let settings = self.settings();
        let entries = shares::local_entries(&settings.sessions_dir, server(settings.development));
        self.menu_shares.locked().list(entries);
        self.menu_captures_tick();
    }

    /// A share a menu asked: the capture as Photos & captures lists it (its upload, if any, reused), shared at once when
    /// its 3D view is made, else once it is (queued for reconstruction when nothing makes it).
    /// As the member of `epoch`, whom what asked it showed.
    pub(super) fn menu_capture_share(self: &Shared, ask: ShareAsk, epoch: u64) -> Result<(), String> {
        let Some(_acting) = self.n4n0.acting(epoch) else {
            return Err(tr_latin("That was for the Orbiters account signed in before: nothing was done.").into());
        };
        if ask.recipients.len() > RECIPIENTS_MAX {
            return Err(fill(tr_latin("A capture goes to at most {max} friends at a time"), &[("max", &RECIPIENTS_MAX)]));
        }
        if !ask.public && ask.recipients.is_empty() {
            return Err(tr_latin("Choose who to share it with").into());
        }
        let name = folder_of(&ask.key);
        let snap = self.view();
        if snap.capture.session_dir.as_deref().is_some_and(|d| folder(d) == name) && (snap.is_capturing() || snap.capture.state == CaptureState::Stopping) {
            return Err(tr_latin("It is still being recorded: share it once it is saved").into());
        }
        {
            let m = self.menu_shares.locked();
            let on_its_way = match m.asked.get(&name) {
                Some(Asked::Waiting { .. }) => true,
                Some(Asked::Job { id, .. }) => snap.capture_shares.iter().any(|j| &j.id == id && j.outcome.is_none()),
                _ => false,
            };
            if on_its_way {
                return Ok(());
            }
        }
        let settings = self.settings();
        let entries = shares::local_entries(&settings.sessions_dir, server(settings.development));
        let entry = entries.iter().find(|e| matches!(e.local, Some(Local::Session(_))) && folder_of(&e.key) == name).cloned();
        let entry = entry.or_else(|| photo_of(&entries, &ask.key));
        let Some(mut entry) = entry else { return Err(tr_latin("This capture is no longer on the computer").into()) };
        // Named as it was asked for.
        let row = CaptureRow { key: ask.key.clone(), ..listed_row(&entry) };
        let made = self.menu_shares.locked().made.contains(&name);
        entry.ready |= made;
        let asked = if entry.ready {
            self.menu_share_job(entry, ask, settings.development, epoch)
        } else {
            let dir = entry.local.as_ref().map(|l| l.path().to_path_buf()).unwrap_or_default();
            let busy = snap.making(&dir) || self.moves.locked().contains_key(&dir);
            if !busy {
                self.make_fastest(dir, false).map_err(|e| fill(tr_latin("Its 3D view cannot be made: {error}"), &[("error", &on_screen(&e.to_string()))]))?;
            }
            Asked::Waiting { entry: Box::new(entry), ask, since: Instant::now(), epoch }
        };
        {
            let mut m = self.menu_shares.locked();
            m.asked.insert(name.clone(), asked);
            // The listing it just read is History's too.
            m.list(entries);
            if !m.listed.iter().any(|e| folder_of(&e.key) == name) {
                m.apart = Some(row);
            }
        }
        self.menu_captures_tick();
        Ok(())
    }

    /// Calls off the share asked for capture `key` while it still waits for its 3D view (batch 1201 B round 2): nothing of it was sent.
    /// False when there is none waiting (none asked, or its upload began).
    pub(super) fn menu_share_cancel(self: &Shared, key: &str) -> bool {
        let gone = {
            let mut m = self.menu_shares.locked();
            let name = folder_of(key);
            let waiting = matches!(m.asked.get(&name), Some(Asked::Waiting { .. }));
            if waiting {
                m.asked.remove(&name);
            }
            waiting
        };
        if gone {
            self.menu_captures_tick();
        }
        gone
    }

    /// Where the share a menu (or the camera's buttons, [`super::explorer`]) asked for capture `key` stands: its 3D view
    /// awaited, its Photos & captures job, or why it could not go. None when nothing was asked.
    pub(super) fn menu_share_state(&self, key: &str) -> Option<AskState> {
        let m = self.menu_shares.locked();
        Some(match m.asked.get(&folder_of(key))? {
            Asked::Waiting { .. } => AskState::Waiting,
            Asked::Job { id, .. } => AskState::Job(id.clone()),
            Asked::Failed(message) => AskState::Failed(message.clone()),
        })
    }

    /// Starts the Photos & captures job sharing `entry` as `ask` says.
    /// Shared as the member of `epoch`, whose account it is (not the one saved when its thread starts).
    fn menu_share_job(self: &Shared, entry: Entry, ask: ShareAsk, development: bool, epoch: u64) -> Asked {
        let id = format!("n4n0-menu-{}", uuid::Uuid::new_v4().simple());
        let recipients =
            ask.recipients.iter().map(|f| orbiters_core::shares::Recipient { vrchat_user_id: f.id.clone(), display_name: f.name.clone() }).collect();
        let share = orbiters_core::shares::Share { public: ask.public, recipients, acknowledge_explicit: ask.acknowledge_explicit, message: String::new() };
        let request = Request { id: id.clone(), server: server(development), entry, extra: Vec::new(), operation: Operation::Share(share) };
        // The tray owns it from here (its work runs on a thread of its own).
        self.capture_share(request, epoch);
        Asked::Job { id, ask, since: Instant::now() }
    }

    /// The VRChat friends a capture can go to: the member's VRChat session when there is one, else VRCX's or VRCNext's.
    pub(super) fn menu_friends(&self) -> Result<Vec<Friend>, String> {
        let users = self.vrchat_source().friends().map_err(|e| fill(tr_latin("Friends could not be read: {error}"), &[("error", &on_screen(&e.to_string()))]))?;
        if users.is_empty() {
            return Err(tr_latin("No VRChat friends found: sign in to VRChat in Orbiters - N4N0, or use VRCX or VRCNext").into());
        }
        Ok(users.into_iter().map(|u| Friend { id: u.id, name: u.display_name }).collect())
    }
}

/// A failure's text as N4N0's screen can draw it. The screen is drawn from a glyph atlas with no Japanese (`orbiters_n4n0_core::text::latin`), and an
/// error was made in the language now: a text this app translated goes back to its English and out again through [`tr_latin`] (French, Spanish and
/// Portuguese say it, Japanese stays English there). What has no translation to go back by (a text with values in it, an operating system's, a
/// server's) is kept, unless Japanese would come out as `?`: then the screen says where the reason is. The toast and the pages have the whole text.
fn on_screen(message: &str) -> String {
    let text = tr_latin(english_of(message));
    if !language().on_avatar_screen() && text.chars().any(|c| c as u32 >= 0x2E80) {
        return tr_latin("the reason is in Orbiters - N4N0's window").into();
    }
    text.to_string()
}

/// A capture's picture for N4N0's menus (its key: the session's folder), as the session's thumbnail.
pub(crate) fn capture_picture(key: &str) -> Option<orbiters_n4n0_core::picture::Rgb> {
    let (width, height, rgba) = orbiters_core::bundle::read_thumbnail(Path::new(key))?;
    let pixels = rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, _]| [r, g, b]).collect();
    Some(orbiters_n4n0_core::picture::Rgb { width: width as usize, height: height as usize, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::shares::ShareJob;
    use crate::state::ReconstructionJob;

    /// A failure on N4N0's screen is Latin whatever the language: Japanese would come out as `?` there (the toast and the pages say it whole).
    #[test]
    fn a_failure_on_the_screen_is_in_a_language_it_can_draw() {
        use orbiters_i18n::{in_language, Language};
        let sign_in = "Sign in to Orbiters in Settings first.";
        for language in Language::ALL {
            let made = in_language(language, || orbiters_i18n::tr(sign_in).to_string());
            let on_screen = in_language(language, || on_screen(&made));
            let drawn = in_language(language, || tr_latin(sign_in).to_string());
            assert_eq!(on_screen, drawn, "{language:?}: what was translated goes back to English and out again as the screen has it");
            assert!(language.on_avatar_screen() || on_screen == sign_in, "{language:?} stays English there");
        }
        // Nothing to go back by (values in it, an operating system's words): kept, unless Japanese would come out as `?`.
        in_language(Language::Ja, || {
            assert_eq!(on_screen("The disk is full"), "The disk is full");
            assert_eq!(on_screen("ディスクがいっぱいです"), "the reason is in Orbiters - N4N0's window");
        });
        in_language(Language::Fr, || assert_eq!(on_screen("ディスクがいっぱいです"), "ディスクがいっぱいです"));
    }

    fn entry(dir: &Path, ready: bool) -> Entry {
        Entry {
            key: dir.to_string_lossy().into(),
            world_id: "wrld_a".into(),
            world_name: "Rooftop".into(),
            taken: 1,
            instance: None,
            source_key: Some(folder(dir)),
            people: Vec::new(),
            local: Some(Local::Session(dir.to_path_buf())),
            remote: None,
            content: Default::default(),
            ready,
            no_keyframes: false,
            picture_mode: None,
            no_depth: false,
            trimmed: false,
            result: None,
            improved: false,
            picture: None,
            size: None,
            layers: Vec::new(),
            edits: None,
            uploaded_edits: None,
        }
    }

    /// Batch 1201 B round 2: a share pressed before the picture's 3D view was made waits for it, shown as such on the picture's card,
    /// and can be called off: nothing is sent, and the card offers it again. One whose upload began cannot be (Photos & captures
    /// stops it); a call-off for another picture does nothing.
    #[test]
    fn a_share_waiting_for_its_3d_view_can_be_called_off_and_one_begun_cannot() {
        use crate::controller::explorer::{offer_id, Command, Offer, Step};
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let dir = PathBuf::from("C:/Sessions/2026-12-02_10-00-00");
        let key = dir.to_string_lossy().into_owned();
        let ask = ShareAsk { key: key.clone(), public: true, ..Default::default() };
        let waiting = Step::Busy { making: true, sent: None };
        let offer = Offer { id: offer_id(&key), key: key.clone(), world_id: "wrld_x".into(), would_earn: None, until_ms: u64::MAX, public: waiting.clone(), people: Step::Idle, stage: Default::default(), fresh: true, off_until_ms: 0 };
        ctl.menu_shares.locked().asked.insert(folder(&dir), Asked::Waiting { entry: Box::new(entry(&dir, false)), ask: ask.clone(), since: Instant::now(), epoch: 0 });
        ctl.update(|st| st.explorer.offer = Some(offer.clone()));
        // Another picture's, or the friends' slot that waits for nothing: nothing.
        ctl.explorer_command(Command::ShareCancel { offer: offer.id ^ 2, public: true }, 0);
        ctl.explorer_command(Command::ShareCancel { offer: offer.id, public: false }, 0);
        assert!(ctl.menu_shares.locked().asked.contains_key(&folder(&dir)));
        assert_eq!(ctl.view().explorer.offer.as_ref().map(|o| o.public.clone()), Some(waiting.clone()));
        // Called off: nothing waits, the button is back.
        ctl.explorer_command(Command::ShareCancel { offer: offer.id, public: true }, 0);
        assert!(!ctl.menu_shares.locked().asked.contains_key(&folder(&dir)), "nothing left to send");
        assert_eq!(ctl.view().explorer.offer.as_ref().map(|o| o.public.clone()), Some(Step::Idle));
        // Its upload begun: it goes on.
        ctl.menu_shares.locked().asked.insert(folder(&dir), Asked::Job { id: "j".into(), ask, since: Instant::now() });
        ctl.update(|st| st.explorer.offer = Some(Offer { public: Step::Busy { making: false, sent: Some(0.2) }, ..offer.clone() }));
        ctl.explorer_command(Command::ShareCancel { offer: offer.id, public: true }, 0);
        assert!(ctl.menu_shares.locked().asked.contains_key(&folder(&dir)));
        assert!(!ctl.menu_share_cancel(&key));
    }

    /// A capture's row follows its recording, its 3D view and its share, by its folder's name whichever path names it.
    #[test]
    fn a_rows_view_and_share_follow_the_recording_the_reconstruction_and_the_job() {
        let mut m = MenuShares::default();
        let mut snap = Snapshot::new(Default::default());
        let dir = PathBuf::from("C:/Sessions/2026-10-29_10-00-00");
        m.list(vec![entry(&dir, false)]);
        let row = |m: &MenuShares, snap: &Snapshot| m.view(snap).history[0].clone();
        assert_eq!(row(&m, &snap).phase, CapturePhase::NoView);
        // The same folder written another way, on the system whose paths have two ways.
        snap.capture.session_dir = Some(if cfg!(windows) { PathBuf::from(r"C:\Sessions\2026-10-29_10-00-00") } else { dir.clone() });
        snap.capture.state = CaptureState::Recording;
        assert_eq!(row(&m, &snap).phase, CapturePhase::Recording);
        snap.capture.state = CaptureState::Idle;
        snap.reconstruct_queue.push(dir.clone());
        assert_eq!(row(&m, &snap).phase, CapturePhase::Waiting);
        snap.reconstruct_queue.clear();
        snap.reconstruction = Some(ReconstructionJob::new(dir.clone(), false));
        assert!(matches!(row(&m, &snap).phase, CapturePhase::Making { .. }));
        snap.reconstruction = None;
        m.made.insert(folder(&dir));
        assert_eq!(row(&m, &snap).phase, CapturePhase::Ready);
        // Its share: on its way, then how it went; the server's explicit answer flags it.
        let name = folder(&dir);
        let ask = ShareAsk { key: entry(&dir, true).key, public: true, ..Default::default() };
        m.asked.insert(name.clone(), Asked::Job { id: "j".into(), ask: ask.clone(), since: Instant::now() - JOB_SHOWS });
        assert_eq!(row(&m, &snap).sharing, Sharing::Idle, "a job no longer kept");
        snap.capture_shares.push(ShareJob { id: "j".into(), key: ask.key.clone(), stage: Default::default(), outcome: None, update: false, refused: None });
        assert_eq!(row(&m, &snap).sharing, Sharing::Busy { public: true, people: 0 });
        snap.capture_shares[0].outcome = Some(Outcome::Failed { message: orbiters_core::shares::EXPLICIT_WARNING.into(), explicit: true });
        let flagged = row(&m, &snap);
        assert_eq!((flagged.sharing, flagged.explicit), (Sharing::Explicit, true));
        snap.capture_shares[0].outcome = Some(Outcome::Failed { message: "Sign in to Orbiters in Settings first.".into(), explicit: false });
        assert_eq!(row(&m, &snap).sharing, Sharing::Failed { message: "Sign in to Orbiters in Settings first.".into() });
        m.asked.insert(name, Asked::Waiting { entry: Box::new(entry(&dir, false)), ask, since: Instant::now(), epoch: 1 });
        assert_eq!(row(&m, &snap).sharing, Sharing::Waiting { public: true, people: 0 });
    }

    #[test]
    fn history_lists_the_newest_sessions_only() {
        let mut m = MenuShares::default();
        let mut entries: Vec<Entry> = (0..HISTORY_MAX + 5).map(|i| entry(&PathBuf::from(format!("C:/S/{i:03}")), true)).collect();
        let mut picture = entry(Path::new("C:/Pictures/a.png"), true);
        picture.local = Some(Local::Picture(PathBuf::from("C:/Pictures/a.png")));
        entries.insert(0, picture);
        m.list(entries);
        let view = m.view(&Snapshot::new(Default::default()));
        assert_eq!(view.history.len(), HISTORY_MAX);
        assert!(view.listed && view.history[0].key.ends_with("000"), "pictures are not 3D captures");
        m.list(Vec::new());
        assert!(m.view(&Snapshot::new(Default::default())).note.starts_with("None on this computer"));
    }

    /// Batch 1332: a photo shared from the overlay's gallery is found by its file, never a capture nor another photo, and the menus are told where
    /// its share stands, though no list has it.
    #[test]
    fn a_photo_shared_from_the_gallery_says_where_its_share_stands() {
        let at = |path: &str| {
            let mut e = entry(Path::new(path), true);
            e.local = Some(Local::Picture(PathBuf::from(path)));
            e
        };
        let entries = [entry(Path::new("C:/S/2026-10-29_10-00-00"), true), at("C:/Pictures/a.png"), at("C:/Pictures/b.png")];
        let found = photo_of(&entries, "C:/Pictures/b.png").expect("the photo");
        assert_eq!(found.key, "C:/Pictures/b.png");
        assert!(photo_of(&entries, "C:/S/2026-10-29_10-00-00").is_none() && photo_of(&entries, "C:/Pictures/gone.png").is_none());

        let mut m = MenuShares::default();
        m.list(entries.to_vec());
        m.apart = Some(listed_row(&found));
        let mut snap = Snapshot::new(Default::default());
        let ask = ShareAsk { key: found.key.clone(), recipients: vec![Friend { id: "usr_a".into(), name: "Ann".into() }], ..Default::default() };
        m.asked.insert(folder_of(&found.key), Asked::Job { id: "j".into(), ask: ask.clone(), since: Instant::now() });
        snap.capture_shares.push(ShareJob { id: "j".into(), key: ask.key.clone(), stage: Default::default(), outcome: None, update: false, refused: None });
        let view = m.view(&snap);
        assert_eq!(view.apart.as_ref().map(|p| p.sharing.clone()), Some(Sharing::Busy { public: false, people: 1 }));
        assert!(view.find(&found.key).is_some_and(|p| !p.shareable()), "one share of it at a time");
        assert!(view.history.iter().all(|row| row.key != found.key), "History stays the captures'");
        snap.capture_shares[0].outcome = Some(Outcome::Failed { message: "Sign in to Orbiters in Settings first.".into(), explicit: false });
        assert!(matches!(m.view(&snap).apart.unwrap().sharing, Sharing::Failed { .. }));
    }
}
