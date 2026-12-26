//! A signed-in account's list read page by page (10WH: friends as they come): what is asked next, who is shown meanwhile, what
//! VRChat's live messages say while pages are missing, and how a read goes on after a cut. The rules themselves, without network
//! or clock, are [`orbiters_core::launcher_reading`]'s.
//!
//! The friends in so far go out beside the list ([`crate::state::Snapshot::friends_coming`]), never as it: the friends column
//! alone reads them. The list itself changes once, when everything is in. The same requests as ever, one a second per kind.
use super::*;
use orbiters_core::launcher_reading::{Answer, Coming, Reading, Step};
use std::cell::Cell;
use std::collections::BTreeSet;

/// Pages this old are not gone on from after a cut: who was offline then may be anywhere by now.
pub(super) const PAGES_FRESH: Duration = RESYNC_AFTER;
/// Up to this many friends, who is in shows with every page and every message; with more, at most every [`HUGE_EVERY`] (each time
/// all of them go to the window).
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
    /// When the first online page was asked for, and when the last answer of any came.
    online_at: Option<Instant>,
    pub(super) last: Instant,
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
fn list_of(whole: orbiters_core::launcher_reading::Whole) -> (Read, BTreeSet<String>) {
    let mut fields = sync::PictureFields::default();
    for (id, v) in &whole.answers {
        fields.count(id, v);
    }
    crate::worlds::profile_pictures::note(&fields.line());
    let mut state = whole.state;
    state.boop_emojis = emojis::offered(state.me.as_ref().map(|m| m.id.as_str()));
    ((state, whole.favourites, whole.worn), whole.missed)
}

/// Everything VRChat says, read once: friends (online pages, then offline pages), the account, favourite groups and who
/// is in them, invites and boops waiting. Each call is paced by the client (one a second per kind).
pub fn read_signed_in(client: &ClientLock) -> Result<Read, Error> {
    let mut vrchat = Turns::new(client);
    let mut reading = Reading::new(Instant::now());
    while let Some(step) = reading.next() {
        let (asked, answer) = ask(&mut vrchat, step);
        reading.takes(step, asked, answer?);
    }
    Ok(list_of(reading.whole(&[], &BTreeSet::new())).0)
}

/// Whether the list on show is `user`'s, read whole in this run.
fn whole_of(view: &crate::state::Snapshot, user: &str) -> bool {
    view.launcher.kept.is_none() && matches!(&view.launcher.source, Source::SignedIn { user_id, .. } if user_id == user)
}

impl Controller {
    /// Reads the list of `by`'s account with `client`, from where the last try was cut when its pages are fresh enough. None: the
    /// sign-in changed meanwhile, and the pages went with it.
    pub(super) fn launcher_read_pages(self: &Shared, client: &Arc<ClientLock>, by: &By) -> Option<Result<Read, Error>> {
        let opens = {
            let mut rt = self.launcher.locked();
            let at = Instant::now();
            let up = rt.following.up_since;
            match rt.reading.as_mut().filter(|r| r.by.user == by.user && r.by.stamp.same(&by.stamp) && r.reading.good(at, PAGES_FRESH)) {
                Some(r) => {
                    // Nothing was missed: VRChat's messages came all along, or the cut was short.
                    let live = r.online_at.is_some_and(|asked| up.is_some_and(|up| up <= asked)) || at.saturating_duration_since(r.last) < MISSED_AFTER;
                    r.reading.resumes(at, live);
                    (r.failed, r.closing) = (None, false);
                    log_info!("friends list: going on from {count} friends already in", count = r.reading.friends_in()); // i18n: not shown (a log line)
                }
                None => rt.reading = Some(Paged { by: by.clone(), reading: Reading::new(at), heard: 0, closing: false, shown_at: None, failed: None, begun: at, online_at: None, last: at }),
            }
            rt.pipeline.is_none()
        };
        // VRChat's messages from before the first page is asked for: what changes while pages come is known.
        if opens {
            self.launcher_pipeline(client.clone(), by.clone());
        }
        let mut vrchat = Turns::new(client);
        loop {
            let step = self.launcher.locked().reading.as_ref()?.reading.next();
            let Some(step) = step else { break };
            let (asked, answer) = ask(&mut vrchat, step);
            // Another sign-in, or none: nothing of the pages stays. (Orbiters asked again about the same one: they wait for it.)
            let session = self.launcher_client();
            if !session.as_ref().is_some_and(|s| s.by.user == by.user && s.by.stamp.same(&by.stamp)) {
                if session.is_some() || !self.view().vrchat_login.waiting {
                    self.launcher.locked().reading = None;
                }
                return None;
            }
            let mut rt = self.launcher.locked();
            let r = rt.reading.as_mut()?;
            match answer {
                Ok(answer) => {
                    if step == (Step::Friends { offline: false, page: 0 }) {
                        r.online_at = Some(asked);
                    }
                    r.last = Instant::now();
                    r.reading.takes(step, asked, answer);
                    // The first of each kind of news at once: the online friends, then who is in which favourite group.
                    let now = !matches!(step, Step::Friends { offline: true, .. });
                    self.launcher_show_coming(&mut rt, client, by, now);
                }
                Err(e) => {
                    r.failed = Some(error_text(&e));
                    self.launcher_show_coming(&mut rt, client, by, true);
                    return Some(Err(e));
                }
            }
        }
        let mut rt = self.launcher.locked();
        let view = self.view();
        let before = if matches!(&view.launcher.source, Source::SignedIn { user_id, .. } if *user_id == by.user) { view.launcher.friends.as_slice() } else { &[] };
        let rt = &mut *rt;
        let r = rt.reading.as_mut()?;
        (r.heard, r.closing) = (r.reading.heard(), true);
        let (read, missed) = list_of(r.reading.whole(before, &rt.missed));
        rt.missed = missed;
        Some(Ok(read))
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

    /// Puts the friends in so far on show, where no whole list of the account's is: `now`, or as often as their number allows.
    /// With the launcher's lock held throughout, so that no older word is written after a newer one.
    fn launcher_show_coming(&self, rt: &mut Runtime, client: &Arc<ClientLock>, by: &By, now: bool) {
        let view = self.view();
        let Some(r) = rt.reading.as_mut() else { return };
        if whole_of(&view, &by.user) || (!r.reading.has_friends() && r.failed.is_none()) {
            return;
        }
        if !now && r.reading.friends_in() > AT_EACH_PAGE && r.shown_at.is_some_and(|t| t.elapsed() < HUGE_EVERY) {
            return;
        }
        if r.shown_at.replace(Instant::now()).is_none() {
            log_info!("friends list: the first {count} friends on show {ms} ms after they were asked for", count = r.reading.friends_in(), ms = r.begun.elapsed().as_millis()); // i18n: not shown (a log line)
        }
        let theirs = matches!(&view.launcher.source, Source::SignedIn { user_id, .. } if *user_id == by.user);
        let (friends, worn, gone, favourites) = r.reading.coming(&|id| view.launcher.friend(id).filter(|_| theirs).cloned());
        // As the whole list will have them: the times until the next boop, what they wear, the worlds named already.
        let mut list = LauncherState { friends, ..LauncherState::default() };
        // Read over from the start, the pages of before being too old: who was in then stays on show until their page is in again.
        if let Some(before) = view.friends_coming.as_ref().filter(|c| c.user_id == by.user) {
            let there: BTreeSet<&str> = list.friends.iter().map(|f| f.id.as_str()).chain(gone.iter().map(String::as_str)).collect();
            let stay: Vec<_> = before.friends.iter().filter(|f| !there.contains(f.id.as_str())).cloned().collect();
            list.friends.extend(stay);
        }
        rt.cooldowns.mark(&mut list.friends, super::now());
        for f in &mut list.friends {
            if let Some(d) = worn.get(&f.id) {
                apply_pictures(&rt.pictures, d, &mut f.look);
            }
        }
        fill_worlds(&mut list, &rt.worlds);
        let coming = Coming {
            user_id: by.user.clone(),
            friends: list.friends,
            gone,
            favourites,
            possible: Possible { live_status: true, invites: true, request_invite: true, boop: true, play: false },
            boop_emojis: emojis::offered(Some(&by.user)),
            failed: r.failed.clone(),
            ..Coming::default()
        };
        self.publish_coming(by, (client, false), coming);
    }

    /// A live message while a list is read: written down for the read. Whether that is all there is to do with it: where no whole
    /// list is on show yet, it changes the friends in so far, and never the list kept from before (whoever acts on the list would
    /// take a word about one person for news of all).
    pub(super) fn launcher_reading_hears(&self, rt: &mut Runtime, by: &By, message: &str) -> bool {
        let Some(r) = rt.reading.as_mut().filter(|r| r.by.user == by.user && r.by.stamp.same(&by.stamp)) else { return false };
        let before = r.reading.heard();
        r.reading.hears(Instant::now(), super::now(), message);
        if r.closing {
            return true;
        }
        if whole_of(&self.view(), &by.user) {
            return false;
        }
        let heard = r.reading.heard() != before;
        if let (true, Some(client)) = (heard, rt.pipeline_client.clone()) {
            self.launcher_show_coming(rt, &client, by, false);
        }
        true
    }
}

impl Runtime {
    /// VRChat's messages do not come any more (the connection dropped, or is another's now).
    pub(super) fn messages_end(&mut self) {
        self.following.pipeline_up = false;
        self.following.up_since = None;
        self.following.pipeline_down.get_or_insert_with(Instant::now);
        if let Some(r) = self.reading.as_mut() {
            r.reading.broke(Instant::now());
        }
    }
}
