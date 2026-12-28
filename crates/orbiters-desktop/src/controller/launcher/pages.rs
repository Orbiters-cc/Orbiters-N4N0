//! A signed-in account's list read page by page (10WH: friends as they come): what is asked next, who is shown meanwhile, what
//! VRChat's live messages say while pages are missing, and how a read goes on after a cut. The rules themselves, without network
//! or clock, are [`orbiters_core::launcher_reading`]'s.
//!
//! The friends in so far go out beside the list ([`crate::state::Snapshot::friends_coming`]), never as it: the friends column
//! alone reads them. The list itself changes once, when everything is in. The same requests as ever, one a second per kind.
use super::*;
use orbiters_core::launcher::Friend;
use orbiters_core::launcher_reading::{Answer, Coming, Now, Reading, Step};
use std::cell::Cell;

/// Up to this many friends, who is in shows with every page; with more, at most every [`HUGE_EVERY`] (each time all of them go to
/// the window). What VRChat says live of one of them shows at once, however many there are.
const AT_EACH_PAGE: usize = 1_000;
const HUGE_EVERY: Duration = Duration::from_secs(5);

/// The read under way, or cut and waiting for its next try.
pub(super) struct Paged {
    pub(super) by: By,
    pub(super) reading: Reading,
    /// How many messages the list made of it has already ([`Reading::since`]).
    heard: usize,
    /// The list is made of it and about to be shown: what VRChat says now waits for that ([`Controller::launcher_read_ends`]), or
    /// it would be said of the old list, gone in the new one, and said again: someone coming online twice.
    closing: bool,
    /// When the friends in so far were last put on show, and why the next page did not come.
    shown_at: Option<Instant>,
    failed: Option<String>,
    /// When it began (for the log).
    begun: Instant,
    /// When the first online page was asked for.
    pub(super) online_at: Option<Instant>,
    /// The sign-in it is read with ([`Client::sign_in_id`]): the same account signed out and in again is another one.
    session: u64,
    /// VRChat's messages were not listened to for [`MISSED_AFTER`] since the online friends were asked for: some may be missing.
    pub(super) missed: bool,
    /// The connection they come on was opened by this read. (One there was before is as it ever was: a whole read makes up for what
    /// it missed.)
    pub(super) opened: bool,
    /// VRChat refused that connection: not asked for again with this read.
    pub(super) refused: bool,
}

impl Paged {
    fn new(by: &By, session: u64) -> Self {
        Paged { by: by.clone(), reading: Reading::new(), heard: 0, closing: false, shown_at: None, failed: None, begun: Instant::now(), online_at: None, session, missed: false, opened: false, refused: false }
    }

    /// VRChat's messages have not come since `down`: whether that is long enough, since who is online was asked, to have missed any.
    fn missing(&self, down: Option<Instant>) -> bool {
        self.online_at.is_some_and(|asked| down.is_some_and(|down| down.max(asked).elapsed() > MISSED_AFTER))
    }
}

/// What [`read_signed_in`] gives: the list, the favourite groups, who wears what.
pub(super) type Read = (LauncherState, Vec<(String, String)>, BTreeMap<String, Decorations>);

/// Asks VRChat for `step`, at its kind's turn; the answer, and when the (first) request left: what VRChat said live before that is
/// in the answer.
fn ask(vrchat: &mut Turns, step: Step) -> (Instant, Result<Answer, Error>) {
    let asked = Cell::new(Instant::now());
    let answer = match step {
        Step::Friends { offline, page } => vrchat
            .ask(Some("friends"), |c| {
                asked.set(Instant::now());
                c.friends_page(offline, page * 100)
            })
            .map(Answer::Items),
        Step::FavouriteGroups => vrchat.ask(Some("favorites"), Client::favourite_groups_value).map(Answer::One),
        Step::Favourites => Client::favourite_friends_value(vrchat).map(Answer::One),
        Step::Account => vrchat
            .ask(Some("auth"), |c| {
                asked.set(Instant::now());
                c.current_user_value()
            })
            .map(Answer::One),
        // Notifications are a nicety: their failure leaves the list.
        Step::Notifications => Ok(Answer::Items(Client::notifications(vrchat).unwrap_or_default())),
        Step::NotificationsV2 => Ok(Answer::Items(
            vrchat
                .ask(Some("notifications"), |c| {
                    asked.set(Instant::now());
                    c.notifications_v2()
                })
                .unwrap_or_default(),
        )),
    };
    (asked.get(), answer)
}

/// The list of a read that is done.
fn list_of(whole: orbiters_core::launcher_reading::Whole) -> Read {
    let mut fields = sync::PictureFields::default();
    for (id, v) in &whole.answers {
        fields.count(id, v);
    }
    orbiters_core::picture_log::note(&fields.line());
    let mut state = whole.state;
    state.boop_emojis = emojis::offered(state.me.as_ref().map(|m| m.id.as_str()));
    (state, whole.favourites, whole.worn)
}

/// Everything VRChat says, read once: friends (online pages, then offline pages), the account, favourite groups and who
/// is in them, invites and boops waiting. Each call is paced by the client (one a second per kind).
pub fn read_signed_in(client: &ClientLock) -> Result<Read, Error> {
    let mut vrchat = Turns::new(client);
    let mut reading = Reading::new();
    while let Some(step) = reading.next() {
        let (asked, answer) = ask(&mut vrchat, step);
        reading.takes(step, asked, answer?);
    }
    Ok(list_of(reading.whole(&|_| None)))
}

/// Whether the list on show is `user`'s, read whole in this run.
fn whole_of(view: &crate::state::Snapshot, user: &str) -> bool {
    view.launcher.kept.is_none() && matches!(&view.launcher.source, Source::SignedIn { user_id, .. } if user_id == user)
}

impl Controller {
    /// Reads the list of `by`'s account with `client`, from where the last try was cut. None: the sign-in changed meanwhile, and the
    /// pages went with it, or the app is quitting.
    pub(super) fn launcher_read_pages(self: &Shared, client: &Arc<ClientLock>, by: &By) -> Option<Result<Read, Error>> {
        // (Never a client's lock under the launcher's.)
        let session = client.locked().sign_in_id();
        let other = {
            let mut rt = self.launcher.locked();
            let down = rt.following.pipeline_down;
            let other = rt.reading.as_ref().is_some_and(|r| r.session != session);
            match rt.reading.as_mut().filter(|r| r.by.user == by.user && r.by.stamp.same(&by.stamp) && r.session == session && r.reading.good()) {
                Some(r) => {
                    // Nothing was missed: VRChat's messages came all along, but for a moment at most.
                    let live = !r.missed && !r.missing(down);
                    r.reading.resumes(Instant::now(), live);
                    (r.failed, r.closing) = (None, false);
                    log_info!("friends list: going on from {count} friends already in", count = r.reading.friends_in()); // i18n: not shown (a log line)
                }
                None => rt.reading = Some(Paged::new(by, session)),
            }
            other
        };
        if other {
            self.forget_coming();
        }
        let mut vrchat = Turns::new(client);
        loop {
            // The app quits: nothing more is asked, and what this read opened closes.
            if self.quitting.load(Ordering::Relaxed) {
                let mut rt = self.launcher.locked();
                if rt.reading.take().is_some_and(|r| r.opened) {
                    if let Some(stop) = &rt.pipeline {
                        stop.store(true, Ordering::Release);
                    }
                }
                return None;
            }
            let step = self.launcher.locked().reading.as_ref()?.reading.next();
            let Some(step) = step else { break };
            let (asked, answer) = ask(&mut vrchat, step);
            // Another sign-in, or none: nothing of the pages stays. (Orbiters asked again about the same one: they wait for it.)
            let now = self.launcher_client();
            if !now.as_ref().is_some_and(|s| s.by.user == by.user && s.by.stamp.same(&by.stamp)) {
                if now.is_some() || !self.view().vrchat_login.waiting {
                    self.launcher.locked().reading = None;
                }
                return None;
            }
            // The same account, signed out and in again meanwhile, or used another way by now: read from the start, that way.
            if now.is_some_and(|s| s.client.locked().sign_in_id() != session) || !self.vrchat_login.locked().is_way(client, false) {
                self.launcher.locked().reading = None;
                self.forget_coming();
                self.launcher_reads_again();
                return None;
            }
            let opens = {
                let mut rt = self.launcher.locked();
                let connected = rt.pipeline.is_some();
                let r = rt.reading.as_mut()?;
                match answer {
                    Ok(answer) => {
                        if step == (Step::Friends { offline: false, page: 0 }) {
                            // Who is online as of now: what was missed before is in it.
                            (r.online_at, r.missed) = (Some(asked), false);
                        }
                        r.reading.takes(step, asked, answer);
                        let opens = !connected && !r.refused;
                        r.opened |= opens;
                        // The first of each kind of news at once: the online friends, then who is in which favourite group.
                        let now = !matches!(step, Step::Friends { offline: true, .. });
                        self.launcher_show_coming(&mut rt, client, by, now);
                        opens
                    }
                    Err(e) => {
                        r.failed = Some(error_text(&e));
                        self.launcher_show_coming(&mut rt, client, by, true);
                        return Some(Err(e));
                    }
                }
            };
            // VRChat's messages from the first answer on, so that what changes while pages come is known; not before it: a VRChat that
            // does not answer, or refuses this sign-in, is asked nothing more than it ever was.
            if opens {
                self.launcher_pipeline(client.clone(), by.clone());
            }
        }
        let mut rt = self.launcher.locked();
        let r = rt.reading.as_mut()?;
        (r.heard, r.closing) = (r.reading.heard(), true);
        Some(Ok(list_of(r.reading.whole(&|id| self.launcher_knows(&by.user, id)))))
    }

    /// The list made of the read is on show (`written`), or could not be: the read is over. What VRChat said since it was made is
    /// said to the list now, in its order, before anything newer.
    pub(super) fn launcher_read_ends(&self, by: &By, written: bool) {
        let mut rt = self.launcher.locked();
        let Some(r) = rt.reading.take() else { return };
        for message in r.reading.since(r.heard) {
            self.launcher_apply_to_list(&mut rt, by, message);
        }
        drop(rt);
        if written {
            log_info!("friends list: whole, {count} friends, {ms} ms after the first were asked for", count = self.view().launcher.friends.len(), ms = r.begun.elapsed().as_millis()); // i18n: not shown (a log line)
        } else {
            self.forget_coming();
        }
    }

    /// Puts the friends in so far on show, where no whole list of the account's is: `now`, or as often as their number allows. Not
    /// before VRChat's first answer: an account none of whose pages came has nothing to put over what is on show (another tool's
    /// copy, which would go for an empty list), and why it failed is said there as ever.
    /// With the launcher's lock held throughout, so that no older word is written after a newer one.
    fn launcher_show_coming(&self, rt: &mut Runtime, client: &Arc<ClientLock>, by: &By, now: bool) {
        let Some(r) = rt.reading.as_mut() else { return };
        if whole_of(&self.view(), &by.user) || r.online_at.is_none() {
            return;
        }
        if !now && r.reading.friends_in() > AT_EACH_PAGE && r.shown_at.is_some_and(|t| t.elapsed() < HUGE_EVERY) {
            return;
        }
        if r.shown_at.replace(Instant::now()).is_none() {
            log_info!("friends list: the first {count} friends on show {ms} ms after they were asked for", count = r.reading.friends_in(), ms = r.begun.elapsed().as_millis()); // i18n: not shown (a log line)
        }
        let (friends, worn, gone, favourites) = r.reading.coming(&|id| self.launcher_knows(&by.user, id));
        let failed = r.failed.clone();
        let coming = Coming {
            user_id: by.user.clone(),
            friends: dressed(rt, friends, &worn),
            gone,
            favourites,
            possible: Possible { live_status: true, invites: true, request_invite: true, boop: true, play: false },
            boop_emojis: emojis::offered(Some(&by.user)),
            failed,
            ..Coming::default()
        };
        self.publish_coming(by, (client, false), coming);
    }

    /// Puts `id` alone on show as they are now, among the friends in so far: VRChat just said something of them.
    fn launcher_show_one(&self, rt: &Runtime, by: &By, id: &str) {
        let Some(r) = rt.reading.as_ref() else { return };
        let (friend, gone) = match r.reading.now(id, &|id| self.launcher_knows(&by.user, id)) {
            Now::In(friend, worn) => (dressed(rt, vec![*friend], &worn.map(|d| (id.to_string(), d)).into_iter().collect()).pop(), false),
            Now::Gone => (None, true),
            Now::Not => return,
        };
        self.change_coming(by, |coming| {
            coming.gone.retain(|g| g != id);
            if gone {
                coming.gone.push(id.to_string());
            }
            match (friend, coming.friends.iter().position(|f| f.id == id)) {
                (Some(friend), Some(i)) => coming.friends[i] = friend,
                (Some(friend), None) => coming.friends.push(friend),
                (None, Some(i)) => drop(coming.friends.remove(i)),
                (None, None) => {}
            }
        });
    }

    /// A live message while a list is read: written down for the read. Whether that is all there is to do with it: where no whole
    /// list is on show yet, it changes the friends in so far, and never the list kept from before (whoever acts on the list would
    /// take a word about one person for news of all).
    pub(super) fn launcher_reading_hears(&self, rt: &mut Runtime, by: &By, message: &str) -> bool {
        let Some(r) = rt.reading.as_mut().filter(|r| r.by.user == by.user && r.by.stamp.same(&by.stamp)) else { return false };
        let about = r.reading.hears(Instant::now(), super::now(), message);
        if r.closing {
            return true;
        }
        if whole_of(&self.view(), &by.user) {
            return false;
        }
        if let Some(id) = about {
            self.launcher_show_one(rt, by, &id);
        }
        true
    }
}

/// `friends` as the whole list will have them: the times until the next boop, what they wear, the worlds named already.
fn dressed(rt: &Runtime, friends: Vec<Friend>, worn: &BTreeMap<String, Decorations>) -> Vec<Friend> {
    let mut list = LauncherState { friends, ..LauncherState::default() };
    rt.cooldowns.mark(&mut list.friends, now());
    for f in &mut list.friends {
        if let Some(d) = worn.get(&f.id) {
            apply_pictures(&rt.pictures, d, &mut f.look);
        }
    }
    fill_worlds(&mut list, &rt.worlds);
    rt.notes.fill(&mut list.friends, false);
    list.friends
}

impl Runtime {
    /// VRChat's messages come (again): whether the read under way missed any before that.
    pub(super) fn messages_begin(&mut self) {
        let down = self.following.pipeline_down.take();
        self.following.pipeline_up = true;
        if let Some(r) = self.reading.as_mut() {
            r.missed |= r.missing(down);
        }
    }

    /// VRChat's messages do not come any more (the connection dropped, or is another's now).
    pub(super) fn messages_end(&mut self) {
        self.following.pipeline_up = false;
        self.following.pipeline_down.get_or_insert_with(Instant::now);
        if let Some(r) = self.reading.as_mut() {
            r.reading.broke(Instant::now());
        }
    }
}
