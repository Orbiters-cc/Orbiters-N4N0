//! Controller logic for shared social notifications (batch 1211):
//! 1. Group photo announcements (`[Group photo]` marker on VRChat `group.announcement` notifications),
//!    including smart "Invite me" routing (join/self-invite without author action when possible, falling back
//!    to `requestInvite`) and the author's 15-minute opt-in auto-invite session for group members.
//! 2. "Want to play with you" notifications received over Orbiters' live push stream, rate-limited to at most
//!    once per day per sender.

use super::notify_sounds::Cue;
use super::{unix_ms, Controller, Shared};
use crate::parts::social_notice::{AutoInviteStatus, GroupPhotoCard, InviteAction, SocialNoticeCommand, WantToPlayAction, WantToPlayCard};
use crate::state::Snapshot;
use orbiters_core::groups::is_group_id;
use orbiters_core::launcher::{Action, Friend, GroupAnnouncement, InstanceAccess, Invite, InviteKind, Notice, Place, Source, Whereabouts};
use orbiters_core::launcher_feed;
use orbiters_core::locks::*;
use orbiters_i18n::{mark, tr};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// How long a group photo announcement card stays up (milliseconds), unless held/pointed at.
pub const GROUP_PHOTO_MS: u64 = 45_000;
/// How long a "Want to play with you" card stays up (milliseconds), unless held/pointed at.
pub const WANT_TO_PLAY_MS: u64 = 15_000;
/// How long a card stays up after its primary action succeeds so the confirmation can be read.
pub const SETTLED_MS: u64 = 6_000;
/// Author's opt-in auto-invite window after posting a group photo announcement (15 minutes).
pub const AUTO_INVITE_MS: u64 = 15 * 60 * 1_000;
/// Minimum interval (seconds) between repeated "Want to play with you" notifications from the same sender (1 day).
pub const WANT_TO_PLAY_NOTIFY_COOLDOWN_SECS: i64 = 86_400;
/// Announcements older than this when first observed on startup are treated as catch-up and not popped up.
const FRESH_ANNOUNCEMENT_SECS: i64 = 180;

pub const INVITE_SENT_SELF: &str = mark("Invite sent to you — check VRChat notifications");
pub const JOINING_WORLD: &str = mark("Joining group photo instance");
pub const REQUEST_SENT: &str = mark("Invite requested from the host");
pub const NO_ROUTE: &str = mark("Not friends with the host and no open group instance found");
pub const NEED_SIGN_IN: &str = mark("Sign in to VRChat in Settings first");

/// Active author-side auto-invite session for one group photo announcement.
#[derive(Clone, Debug)]
pub(crate) struct AutoInviteSession {
    pub group_id: String,
    pub group_name: String,
    pub account_id: String,
    pub started_at_s: i64,
    pub until_ms: u64,
    pub handled_requests: HashSet<String>,
    pub sent_count: u32,
}

#[derive(Default)]
pub(crate) struct Runtime {
    next_id: u64,
    account: Option<String>,
    bootstrapped: bool,
    seen_announcements: HashSet<String>,
    auto_invite: Option<AutoInviteSession>,
    /// `from_vrchat_id -> last notified Unix seconds`, persisted to disk so restarts respect the daily limit.
    want_to_play_notified: HashMap<String, i64>,
    notified_loaded: bool,
}

impl Runtime {
    fn alloc_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }
}

/// Which fast route "Invite me" chooses for a [`GroupPhotoCard`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InviteRoute {
    /// Poster's visible instance is joinable without asking (public, friends+, friends, or same-group instance).
    DirectPlace(Place),
    /// Check the group's active instances first; if unambiguous (or poster isn't a friend), join/self-invite there,
    /// otherwise request an invite directly from the poster.
    GroupOrRequest { group_id: Option<String>, author_friend: bool },
}

/// Pure route selector for "Invite me" on a group photo announcement (unit tested).
///
/// Priority:
/// 1. If the poster is in our friends list with a visible `Whereabouts::World(place)` that is either joinable
///    without asking OR belongs to the announcing group (`~group(grp_…)`), go straight there (self-invite or
///    public direct join) — zero action needed from the poster.
/// 2. Otherwise inspect `GET /groups/{g}/instances` and fall back to `requestInvite` to the poster (which the
///    poster's N4N0 can answer automatically when they left auto-invite enabled).
pub(crate) fn choose_invite_route(card: &GroupPhotoCard, me_id: &str, friends: &[Friend]) -> InviteRoute {
    let is_friend = |id: &str| friends.iter().any(|f| f.id == id);
    if let Some(author) = friends.iter().find(|f| !card.author_id.is_empty() && f.id == card.author_id) {
        if let Whereabouts::World(place) = &author.whereabouts {
            let direct = launcher_feed::joinable_without_asking(&place.instance_id, me_id, &is_friend);
            let same_group = !card.group_id.is_empty() && launcher_feed::instance_group_id(&place.instance_id) == Some(card.group_id.as_str());
            if direct || same_group {
                return InviteRoute::DirectPlace(place.clone());
            }
        }
        return InviteRoute::GroupOrRequest {
            group_id: is_group_id(&card.group_id).then(|| card.group_id.clone()),
            author_friend: true,
        };
    }
    InviteRoute::GroupOrRequest {
        group_id: is_group_id(&card.group_id).then(|| card.group_id.clone()),
        author_friend: false,
    }
}

/// Whether an incoming invite request should be auto-answered by an active [`AutoInviteSession`].
pub(crate) fn should_auto_invite(session: &AutoInviteSession, req: &Invite, now_ms: u64) -> bool {
    if session.until_ms <= now_ms {
        return false;
    }
    if req.kind != InviteKind::Request {
        return false;
    }
    if req.from_id.is_empty() || req.from_id == session.account_id {
        return false;
    }
    if req.received_at > 0 && req.received_at < session.started_at_s - 5 {
        return false;
    }
    !session.handled_requests.contains(&req.id)
}

/// Whether `session` still auto-answers for `group_id` on `account_id` at `now_ms` (not stopped, not over).
pub(crate) fn auto_invite_still(session: &AutoInviteSession, group_id: &str, account_id: &str, now_ms: u64) -> bool {
    session.group_id == group_id && session.account_id == account_id && now_ms < session.until_ms
}

/// Whether a "Want to play with you" notification from a sender may show & play its sound at `now_s`.
/// Refreshes from the same sender are suppressed for 24 hours (`WANT_TO_PLAY_NOTIFY_COOLDOWN_SECS`).
pub(crate) fn should_notify_want_to_play(last_notified: Option<i64>, now_s: i64) -> bool {
    last_notified.is_none_or(|at| now_s - at >= WANT_TO_PLAY_NOTIFY_COOLDOWN_SECS)
}

/// How recent a group's post must be to be the one a just-arrived announcement is about (seconds).
const MARKED_POST_SECS: i64 = 15 * 60;

/// The newest group photo post among `posts` made in the last [`MARKED_POST_SECS`] by someone else than `me_id`.
pub(crate) fn marked_post<'a>(posts: &'a [orbiters_core::groups::Post], now_s: i64, me_id: &str) -> Option<&'a orbiters_core::groups::Post> {
    posts
        .iter()
        .filter(|p| orbiters_core::groups::parse_group_photo_marker(&p.text).is_some() && p.author_id != me_id)
        .filter_map(|p| Some((p, launcher_feed::seconds(p.created_at.as_deref()?)?)))
        .filter(|(_, at)| (now_s - at).abs() <= MARKED_POST_SECS)
        .max_by_key(|(_, at)| *at)
        .map(|(p, _)| p)
}

fn notified_path() -> PathBuf {
    orbiters_core::paths::local_data_root().join("social-play-notified.json")
}

fn load_notified() -> HashMap<String, i64> {
    if cfg!(test) {
        return HashMap::new();
    }
    std::fs::read_to_string(notified_path())
        .ok()
        .and_then(|s| serde_json::from_str::<HashMap<String, i64>>(&s).ok())
        .unwrap_or_default()
}

fn save_notified(map: &HashMap<String, i64>) {
    if cfg!(test) {
        return;
    }
    let path = notified_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(map) {
        let _ = std::fs::write(&path, json);
    }
}

fn now_s() -> i64 {
    (unix_ms() / 1000) as i64
}

/// Whether the client is still `me`'s, asked as a request is about to take it (nobody holds it while VRChat answers).
fn still(c: &orbiters_core::vrchat_api::Client, me: &str) -> Result<(), orbiters_core::vrchat_api::Error> {
    if c.signed_in_user_id() == Some(me) { Ok(()) } else { Err(orbiters_core::vrchat_api::Error::Unauthorized) }
}

impl Controller {
    /// Observes changes to `snap.launcher`: surfaces new `[Group photo]` announcements and feeds the author's
    /// active 15-minute auto-invite session with fresh incoming `requestInvite` notifications.
    pub(super) fn social_notice_observe(&self, snap: &Snapshot) {
        let account = match &snap.launcher.source {
            Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id.clone()),
            _ => None,
        };
        let now_ms = unix_ms();
        let now_sec = (now_ms / 1000) as i64;

        let mut fresh_photo: Option<GroupAnnouncement> = None;
        // Announcements whose notification did not carry the marker: VRChat may send only part of the post's words, so
        // the group's newest posts are read once to learn whether it was a group photo.
        let mut to_check: Vec<GroupAnnouncement> = Vec::new();
        let mut auto_requests: Vec<(String, String, String, String)> = Vec::new();
        let mut expired_auto = false;
        let in_world = super::social::own_instance(snap).is_some();

        {
            let mut rt = self.social_notice.locked();
            if rt.account != account {
                rt.account = account.clone();
                rt.bootstrapped = false;
                rt.seen_announcements.clear();
                if rt.auto_invite.as_ref().is_some_and(|s| Some(&s.account_id) != account.as_ref()) {
                    rt.auto_invite = None;
                    expired_auto = true;
                }
            }

            if let Some(me_id) = account.as_deref() {
                if !rt.bootstrapped {
                    // On first snapshot for an account, silence old catch-up announcements while still allowing
                    // any fresh one from the last few minutes to surface.
                    for ann in &snap.launcher.group_announcements {
                        if ann.received_at > 0 && now_sec - ann.received_at > FRESH_ANNOUNCEMENT_SECS {
                            rt.seen_announcements.insert(ann.id.clone());
                        }
                    }
                    rt.bootstrapped = true;
                }

                for ann in &snap.launcher.group_announcements {
                    if rt.seen_announcements.contains(&ann.id) {
                        continue;
                    }
                    rt.seen_announcements.insert(ann.id.clone());
                    if !ann.author_id.is_empty() && ann.author_id == me_id {
                        continue;
                    }
                    if !ann.group_photo {
                        if is_group_id(&ann.group_id) && !to_check.iter().any(|a| a.group_id == ann.group_id) {
                            to_check.push(ann.clone());
                        }
                        continue;
                    }
                    if fresh_photo.is_none() {
                        fresh_photo = Some(ann.clone());
                    }
                }

                // Check active author auto-invite session. A request is taken only while the poster is in an instance to
                // invite to: one that comes while they travel waits for the next look instead of being lost.
                if let Some(session) = rt.auto_invite.as_mut() {
                    // (Answers go by themselves, so none through another computer.)
                    if session.until_ms <= now_ms || snap.vrchat_login.through.is_some() {
                        rt.auto_invite = None;
                        expired_auto = true;
                    } else if session.account_id == me_id && in_world {
                        for inv in &snap.launcher.invites {
                            if should_auto_invite(session, inv, now_ms) {
                                session.handled_requests.insert(inv.id.clone());
                                auto_requests.push((session.group_id.clone(), session.account_id.clone(), inv.id.clone(), inv.from_id.clone()));
                            }
                        }
                    }
                }
            }
        }

        if expired_auto {
            self.update_if(|s| {
                if s.social_notice.auto_invite.is_some() {
                    s.social_notice.auto_invite = None;
                    true
                } else {
                    false
                }
            });
        }

        if let Some(ann) = fresh_photo {
            self.show_group_photo(ann, snap);
        }

        if let (Some(me_id), false) = (account.clone(), to_check.is_empty()) {
            if let Some(ctl) = self.shared() {
                let _ = std::thread::Builder::new().name("group-photo-posts".into()).spawn(move || {
                    for ann in to_check {
                        ctl.confirm_group_photo_from_posts(ann, &me_id);
                    }
                });
            }
        }

        for (group_id, account_id, notif_id, from_id) in auto_requests {
            if let Some(ctl) = self.shared() {
                let _ = std::thread::Builder::new().name("group-photo-autoinvite".into()).spawn(move || {
                    ctl.run_auto_invite(&group_id, &account_id, &notif_id, &from_id);
                });
            }
        }
    }

    /// Puts up the group photo card for `ann` (its marker already stripped) and plays its sound.
    fn show_group_photo(&self, ann: GroupAnnouncement, snap: &Snapshot) {
        let now_ms = unix_ms();
        let id = self.social_notice.locked().alloc_id();
        let author_name = if !ann.author_name.is_empty() {
            ann.author_name.clone()
        } else {
            snap.launcher.friend(&ann.author_id).map(|f| f.name.clone()).unwrap_or_default()
        };
        let card = GroupPhotoCard {
            id,
            notification_id: ann.id.clone(),
            group_id: ann.group_id.clone(),
            group_name: ann.group_name.clone(),
            group_icon: ann.group_icon.clone(),
            title: ann.title.clone(),
            message: ann.message.clone(),
            author_id: ann.author_id.clone(),
            author_name,
            until_ms: now_ms + GROUP_PHOTO_MS,
            for_ms: GROUP_PHOTO_MS,
            action: InviteAction::Idle,
        };
        let need_group = is_group_id(&card.group_id) && (card.group_name.is_empty() || card.group_icon.is_empty());
        let group_id = card.group_id.clone();
        let notice_title = if !card.group_name.is_empty() {
            card.group_name.clone()
        } else {
            tr("Group photo").to_string()
        };
        let notice_sub = if !card.message.is_empty() {
            card.message.clone()
        } else if !card.title.is_empty() {
            card.title.clone()
        } else {
            tr(crate::desktop_notify::STR_GROUP_PHOTO_ANNOUNCEMENT).to_string()
        };
        let desktop_card = crate::desktop_notify::DesktopNotice::new(
            Cue::GroupPhoto,
            crate::desktop_notify::NotifyKind::GroupPhoto,
            notice_title,
            notice_sub,
            crate::desktop_notify::group_route(&card.group_id),
        )
        .numbered(card.id);
        self.update(|s| {
            s.social_notice.group_photo = Some(card);
        });
        self.notify_sound_with(Cue::GroupPhoto, None, desktop_card);
        if need_group {
            if let Some(ctl) = self.shared() {
                let _ = std::thread::Builder::new().name("group-photo-meta".into()).spawn(move || {
                    ctl.hydrate_group_photo_card(id, &group_id);
                });
            }
        }
    }

    /// An announcement whose notification did not show the marker: the group's newest posts say whether it was a group
    /// photo (a post made in the last minutes whose words end with it). Shown as one when so.
    fn confirm_group_photo_from_posts(&self, ann: GroupAnnouncement, me_id: &str) {
        let Some(session) = self.vrchat_session().filter(|s| s.by.user == me_id) else { return };
        let Ok(Ok(posts)) = session.client.detached("social_group_posts", |_| Ok(()), |c| Ok(c.group_posts(&ann.group_id, 0))) else { return };
        let Some(post) = marked_post(&posts.items, now_s(), me_id) else { return };
        if self.social_notice.locked().account.as_deref() != Some(me_id) {
            return;
        }
        let mut shown = ann;
        shown.group_photo = true;
        shown.title = post.title.clone();
        shown.message = orbiters_core::groups::parse_group_photo_marker(&post.text).unwrap_or_default();
        if !post.author_id.is_empty() {
            if post.author_id != shown.author_id {
                shown.author_name.clear();
            }
            shown.author_id = post.author_id.clone();
        }
        let snap = self.view();
        self.show_group_photo(shown, &snap);
    }

    /// Fills in missing group name or icon on a newly received [`GroupPhotoCard`] via `GET /groups/{g}`.
    fn hydrate_group_photo_card(&self, card_id: u64, group_id: &str) {
        let Some(session) = self.vrchat_session() else { return };
        let Ok(Ok(group)) = session.client.detached("social_group_card", |_| Ok(()), |c| Ok(c.group(group_id))) else { return };
        self.update_if(|s| {
            let Some(card) = s.social_notice.group_photo.as_mut().filter(|c| c.id == card_id) else {
                return false;
            };
            let mut changed = false;
            if card.group_name.is_empty() && !group.name.is_empty() {
                card.group_name = group.name.clone();
                changed = true;
            }
            if card.group_icon.is_empty() && !group.icon_url.is_empty() {
                card.group_icon = group.icon_url.clone();
                changed = true;
            }
            changed
        });
    }

    /// Starts the author's 15-minute auto-invite window after posting a `[Group photo]` announcement.
    pub(super) fn social_notice_start_auto_invite(&self, group_id: String, group_name: String, account_id: String) {
        let now_ms = unix_ms();
        let until_ms = now_ms + AUTO_INVITE_MS;
        {
            let mut rt = self.social_notice.locked();
            rt.auto_invite = Some(AutoInviteSession {
                group_id: group_id.clone(),
                group_name: group_name.clone(),
                account_id,
                started_at_s: (now_ms / 1000) as i64,
                until_ms,
                handled_requests: HashSet::new(),
                sent_count: 0,
            });
        }
        self.update(|s| {
            s.social_notice.auto_invite = Some(AutoInviteStatus {
                group_id,
                group_name,
                until_ms,
                sent_count: 0,
            });
        });
    }

    /// Auto-answers one `requestInvite` from `from_id` if and only if they are a member of `group_id`.
    fn run_auto_invite(&self, group_id: &str, account_id: &str, notif_id: &str, from_id: &str) {
        let retry_later = || {
            if let Some(s) = self.social_notice.locked().auto_invite.as_mut() {
                s.handled_requests.remove(notif_id);
            }
        };
        let Some(session) = self.vrchat_session().filter(|s| s.by.user == account_id) else { return retry_later() };
        // Strictly members of that group only.
        let is_member = matches!(session.client.detached("social_group_member", |_| Ok(()), |c| Ok(c.group_member(group_id, from_id))), Ok(Ok(Some(_))));
        if !is_member {
            return;
        }
        // Read again just before it goes: Stop, the end of the 15 minutes or another post may have come meanwhile, and the
        // poster may have moved (the invite is to where they are now, never to where they were).
        if !self.social_notice.locked().auto_invite.as_ref().is_some_and(|s| auto_invite_still(s, group_id, account_id, unix_ms())) {
            return;
        }
        let Some(location) = super::social::own_instance(&self.view()) else { return retry_later() };
        if session.client.detached("social_auto_invite", |_| Ok(()), |c| c.invite(from_id, &location, None)).is_err() {
            return;
        }
        let _ = session.client.detached("social_hide_notif", |_| Ok(()), |c| c.hide_notification(notif_id));
        let mut count = None;
        {
            let mut rt = self.social_notice.locked();
            if let Some(s) = rt.auto_invite.as_mut().filter(|s| s.group_id == group_id && s.account_id == account_id) {
                s.sent_count = s.sent_count.saturating_add(1);
                count = Some(s.sent_count);
            }
        }
        if let Some(sent_count) = count {
            self.update_if(|s| {
                let Some(st) = s.social_notice.auto_invite.as_mut().filter(|st| st.group_id == group_id) else {
                    return false;
                };
                st.sent_count = sent_count;
                true
            });
        }
    }

    /// Shows the "Want to play with you" notification and plays the stardust cue, enforcing the once-per-day
    /// per-sender notification limit (even when a sender refreshes their button).
    pub(super) fn social_notice_want_to_play(&self, from_id: String, from_name: String, from_icon: String, subtitle: String) {
        let now_ms = unix_ms();
        let now_sec = (now_ms / 1000) as i64;
        let card_id = {
            let mut rt = self.social_notice.locked();
            if !rt.notified_loaded {
                rt.want_to_play_notified = load_notified();
                rt.notified_loaded = true;
            }
            let last = rt.want_to_play_notified.get(&from_id).copied();
            if !should_notify_want_to_play(last, now_sec) {
                return;
            }
            rt.want_to_play_notified.retain(|_, &mut ts| now_sec - ts < WANT_TO_PLAY_NOTIFY_COOLDOWN_SECS * 2);
            rt.want_to_play_notified.insert(from_id.clone(), now_sec);
            save_notified(&rt.want_to_play_notified);
            rt.alloc_id()
        };
        let snap = self.view();
        let can_invite = matches!(snap.launcher.source, Source::SignedIn { .. }) && !snap.launcher.elsewhere && super::social::own_instance(&snap).is_some();
        let card = WantToPlayCard {
            id: card_id,
            from_id,
            from_name,
            from_icon,
            subtitle,
            can_invite,
            action: WantToPlayAction::Idle,
            until_ms: now_ms + WANT_TO_PLAY_MS,
            for_ms: WANT_TO_PLAY_MS,
        };
        let desktop_sub = if !card.subtitle.is_empty() {
            tr!("Wants to play · {place}", place = card.subtitle.as_str())
        } else {
            tr(crate::desktop_notify::STR_WANTS_TO_PLAY).to_string()
        };
        let desktop_card = crate::desktop_notify::DesktopNotice::new(
            Cue::WantToPlay,
            crate::desktop_notify::NotifyKind::WantToPlay,
            card.from_name.clone(),
            desktop_sub,
            crate::desktop_notify::social_user_route(&card.from_id),
        )
        .of(crate::desktop_notify::Person { picture: card.from_icon.clone(), ..crate::desktop_notify::Person::new(&card.from_id, &card.from_name) })
        .numbered(card.id);
        self.update(|s| {
            s.social_notice.want_to_play = Some(card);
        });
        self.notify_sound_with(Cue::WantToPlay, None, desktop_card);
    }

    /// Handles UI/overlay commands for group photo & want-to-play notifications.
    pub fn social_notice_command(self: &Shared, command: SocialNoticeCommand) {
        let now_ms = unix_ms();
        match command {
            SocialNoticeCommand::DismissGroupPhoto { id } => {
                self.update_if(|s| {
                    if s.social_notice.group_photo.as_ref().is_some_and(|c| c.id == id) {
                        s.social_notice.group_photo = None;
                        true
                    } else {
                        false
                    }
                });
            }
            SocialNoticeCommand::PointedGroupPhoto { id } | SocialNoticeCommand::HeldGroupPhoto { id } => {
                self.update_if(|s| {
                    let Some(c) = s.social_notice.group_photo.as_mut().filter(|c| c.id == id && c.up(now_ms)) else {
                        return false;
                    };
                    let want = now_ms + c.for_ms.min(GROUP_PHOTO_MS);
                    if want > c.until_ms {
                        c.until_ms = want;
                        true
                    } else {
                        false
                    }
                });
            }
            SocialNoticeCommand::GroupPhotoInviteMe { id } => {
                let card = self.view().social_notice.group_photo.clone().filter(|c| c.id == id && c.pressable());
                let Some(card) = card else { return };
                self.update(|s| {
                    if let Some(c) = s.social_notice.group_photo.as_mut().filter(|c| c.id == id) {
                        c.action = InviteAction::Working;
                        c.until_ms = c.until_ms.max(now_ms + GROUP_PHOTO_MS);
                    }
                });
                let ctl = self.clone();
                let _ = std::thread::Builder::new().name("group-photo-invite-me".into()).spawn(move || {
                    orbiters_core::vrchat_api::through::carry::pressed(|| ctl.execute_group_photo_invite_me(card));
                });
            }
            SocialNoticeCommand::StopAutoInvite => {
                self.social_notice.locked().auto_invite = None;
                self.update_if(|s| {
                    if s.social_notice.auto_invite.is_some() {
                        s.social_notice.auto_invite = None;
                        true
                    } else {
                        false
                    }
                });
            }
            SocialNoticeCommand::DismissWantToPlay { id } => {
                self.update_if(|s| {
                    if s.social_notice.want_to_play.as_ref().is_some_and(|c| c.id == id) {
                        s.social_notice.want_to_play = None;
                        true
                    } else {
                        false
                    }
                });
            }
            SocialNoticeCommand::PointedWantToPlay { id } | SocialNoticeCommand::HeldWantToPlay { id } => {
                self.update_if(|s| {
                    let Some(c) = s.social_notice.want_to_play.as_mut().filter(|c| c.id == id && c.up(now_ms)) else {
                        return false;
                    };
                    let want = now_ms + c.for_ms.min(WANT_TO_PLAY_MS);
                    if want > c.until_ms {
                        c.until_ms = want;
                        true
                    } else {
                        false
                    }
                });
            }
            SocialNoticeCommand::WantToPlayAct { id } => {
                let card = self.view().social_notice.want_to_play.clone().filter(|c| c.id == id && c.pressable());
                let Some(card) = card else { return };
                if !card.can_invite {
                    self.update_if(|s| {
                        if s.social_notice.want_to_play.as_ref().is_some_and(|c| c.id == id) {
                            s.social_notice.want_to_play = None;
                            true
                        } else {
                            false
                        }
                    });
                    return;
                }
                self.update(|s| {
                    if let Some(c) = s.social_notice.want_to_play.as_mut().filter(|c| c.id == id) {
                        c.action = WantToPlayAction::Sending;
                        c.until_ms = c.until_ms.max(now_ms + WANT_TO_PLAY_MS);
                    }
                });
                let ctl = self.clone();
                let _ = std::thread::Builder::new().name("want-to-play-invite".into()).spawn(move || {
                    orbiters_core::vrchat_api::through::carry::pressed(|| ctl.execute_want_to_play_invite(card));
                });
            }
        }
    }

    fn execute_group_photo_invite_me(self: &Shared, card: GroupPhotoCard) {
        let snap = self.view();
        let me_id = match &snap.launcher.source {
            Source::SignedIn { user_id, .. } if !user_id.is_empty() => user_id.clone(),
            _ => {
                self.finish_group_photo(card.id, InviteAction::Failed { reason: tr(NEED_SIGN_IN).into() });
                return;
            }
        };
        let Some(session) = self.vrchat_session().filter(|s| s.by.user == me_id) else {
            self.finish_group_photo(card.id, InviteAction::Failed { reason: tr(NEED_SIGN_IN).into() });
            return;
        };
        let mine = |c: &orbiters_core::vrchat_api::Client| still(c, &me_id);
        let running_mode = match snap.launcher.game {
            orbiters_core::launcher::Game::Running(m) => Some(m),
            _ => None,
        };

        // The launcher's own routes, as Join on a friend's profile: owner's rule 1 (VRChat not running: it starts IN the
        // place) and rule 2 (in game: a public place is joined directly, any other goes as an invite to oneself).
        let send_place = |place: &Place| -> InviteAction {
            let action = crate::desktop_notify::join_action(&snap, place.clone());
            match self.launcher_do(Action::As { account: me_id.clone(), action: Box::new(action) }) {
                Some(Notice::Error(reason)) | Some(Notice::Failed { text: reason, .. }) => InviteAction::Failed { reason },
                _ if running_mode.is_some() && place.access != InstanceAccess::Public => InviteAction::Joined { label: tr(INVITE_SENT_SELF).into() },
                _ => InviteAction::Joined { label: tr(JOINING_WORLD).into() },
            }
        };

        let result = match choose_invite_route(&card, &me_id, &snap.launcher.friends) {
            InviteRoute::DirectPlace(place) => send_place(&place),
            InviteRoute::GroupOrRequest { group_id, author_friend } => {
                let group_inst = group_id
                    .as_deref()
                    .and_then(|g| session.client.detached("social_group_instances", mine, |c| Ok(c.group_instances(g))).ok()?.ok())
                    .unwrap_or_default();
                // Unambiguous single group instance (or non-friend picking the largest active group instance):
                // join/self-invite directly without waiting on the author!
                let pick_group = group_inst.len() == 1 || (!author_friend && !group_inst.is_empty());
                if pick_group {
                    let best = &group_inst[0];
                    if let Some(place) = launcher_feed::place(&best.location, &best.world_name) {
                        send_place(&place)
                    } else if author_friend {
                        match session.client.detached("social_request_invite", mine, |c| c.request_invite(&card.author_id)) {
                            Ok(()) => InviteAction::Requested,
                            Err(e) => InviteAction::Failed { reason: format!("{e}") },
                        }
                    } else {
                        InviteAction::Failed { reason: tr(NO_ROUTE).into() }
                    }
                } else if author_friend {
                    match session.client.detached("social_request_invite", mine, |c| c.request_invite(&card.author_id)) {
                        Ok(()) => InviteAction::Requested,
                        Err(e) => InviteAction::Failed { reason: format!("{e}") },
                    }
                } else {
                    InviteAction::Failed { reason: tr(NO_ROUTE).into() }
                }
            }
        };
        if matches!(result, InviteAction::Requested) {
            self.social_sent(&me_id, &card.author_id, orbiters_core::social::Kind::Request { message: String::new(), photo: None });
        }
        self.finish_group_photo(card.id, result);
    }

    fn finish_group_photo(&self, id: u64, action: InviteAction) {
        let now_ms = unix_ms();
        if let InviteAction::Failed { reason } = &action {
            self.failed_on_the_desktop(id, reason, &crate::desktop_notify::group_route(""));
        }
        let ok = matches!(action, InviteAction::Joined { .. } | InviteAction::Requested);
        self.update_if(|s| {
            let Some(c) = s.social_notice.group_photo.as_mut().filter(|c| c.id == id) else {
                return false;
            };
            c.action = action;
            c.until_ms = now_ms + if ok { SETTLED_MS } else { GROUP_PHOTO_MS };
            c.for_ms = if ok { SETTLED_MS } else { GROUP_PHOTO_MS };
            true
        });
    }

    fn execute_want_to_play_invite(&self, card: WantToPlayCard) {
        let snap = self.view();
        let me_id = match &snap.launcher.source {
            Source::SignedIn { user_id, .. } if !user_id.is_empty() => user_id.clone(),
            _ => {
                self.finish_want_to_play(card.id, WantToPlayAction::Failed { reason: tr(NEED_SIGN_IN).into() });
                return;
            }
        };
        let Some(location) = super::social::own_instance(&snap) else {
            self.finish_want_to_play(card.id, WantToPlayAction::Failed { reason: tr("Join an instance first").into() });
            return;
        };
        let Some(session) = self.vrchat_session().filter(|s| s.by.user == me_id) else {
            self.finish_want_to_play(card.id, WantToPlayAction::Failed { reason: tr(NEED_SIGN_IN).into() });
            return;
        };
        let outcome = match session.client.detached("social_invite", |c| still(c, &me_id), |c| c.invite(&card.from_id, &location, None)) {
            Ok(()) => {
                let desktop_card = crate::desktop_notify::DesktopNotice::new(
                    Cue::Sent,
                    crate::desktop_notify::NotifyKind::SentInvite,
                    tr("Invite sent"),
                    tr!("Sent to {name}", name = card.from_name.as_str()),
                    crate::desktop_notify::social_user_route(&card.from_id),
                )
                .of(crate::desktop_notify::Person { picture: card.from_icon.clone(), ..crate::desktop_notify::Person::new(&card.from_id, &card.from_name) });
                self.notify_sound_with(Cue::Sent, None, desktop_card);
                WantToPlayAction::Invited
            }
            Err(e) => WantToPlayAction::Failed { reason: format!("{e}") },
        };
        self.finish_want_to_play(card.id, outcome);
    }

    fn finish_want_to_play(&self, id: u64, action: WantToPlayAction) {
        let now_ms = unix_ms();
        if let WantToPlayAction::Failed { reason } = &action {
            self.failed_on_the_desktop(id, reason, crate::desktop_notify::FRIENDS);
        }
        let ok = matches!(action, WantToPlayAction::Invited);
        self.update_if(|s| {
            let Some(c) = s.social_notice.want_to_play.as_mut().filter(|c| c.id == id) else {
                return false;
            };
            c.action = action;
            c.until_ms = now_ms + if ok { SETTLED_MS } else { WANT_TO_PLAY_MS };
            c.for_ms = if ok { SETTLED_MS } else { WANT_TO_PLAY_MS };
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "usr_00000000-0000-4000-8000-000000000001";
    const HOST: &str = "usr_00000000-0000-4000-8000-000000000002";
    const OTHER: &str = "usr_00000000-0000-4000-8000-000000000003";
    const GRP: &str = "grp_00000000-0000-4000-8000-0000000000aa";
    const WRLD: &str = "wrld_00000000-0000-4000-8000-000000000010";

    fn card(author_id: &str, group_id: &str) -> GroupPhotoCard {
        GroupPhotoCard {
            id: 1,
            notification_id: "not_1".into(),
            group_id: group_id.into(),
            group_name: "Orbiters Crew".into(),
            group_icon: String::new(),
            title: "Group shot".into(),
            message: "Meet at the plaza!".into(),
            author_id: author_id.into(),
            author_name: "Nova".into(),
            until_ms: 100_000,
            for_ms: GROUP_PHOTO_MS,
            action: InviteAction::Idle,
        }
    }

    fn friend_at(id: &str, whereabouts: Whereabouts) -> Friend {
        Friend { id: id.into(), name: "Nova".into(), whereabouts, ..Default::default() }
    }

    #[test]
    fn invite_me_prefers_direct_place_for_visible_joinable_or_same_group_host() {
        // Host in Friends+ -> DirectPlace (no author action needed).
        let fplus = launcher_feed::place(&format!("{WRLD}:123~hidden({HOST})~region(eu)"), "Plaza").unwrap();
        let r = choose_invite_route(&card(HOST, GRP), ME, &[friend_at(HOST, Whereabouts::World(fplus.clone()))]);
        assert_eq!(r, InviteRoute::DirectPlace(fplus));

        // Host in same group's members-only instance -> DirectPlace (recipient is a group member receiving the announcement!).
        let grp_inst = launcher_feed::place(&format!("{WRLD}:555~group({GRP})~groupAccessType(members)~region(us)"), "Studio").unwrap();
        let r = choose_invite_route(&card(HOST, GRP), ME, &[friend_at(HOST, Whereabouts::World(grp_inst.clone()))]);
        assert_eq!(r, InviteRoute::DirectPlace(grp_inst));

        // Host in Private -> GroupOrRequest with author_friend == true.
        let r = choose_invite_route(&card(HOST, GRP), ME, &[friend_at(HOST, Whereabouts::Private)]);
        assert_eq!(r, InviteRoute::GroupOrRequest { group_id: Some(GRP.into()), author_friend: true });

        // Host not a friend -> GroupOrRequest with author_friend == false (falls back to group_instances lookup).
        let r = choose_invite_route(&card(HOST, GRP), ME, &[]);
        assert_eq!(r, InviteRoute::GroupOrRequest { group_id: Some(GRP.into()), author_friend: false });
    }

    #[test]
    fn auto_invite_session_only_admits_fresh_requests_within_window() {
        let started_ms = 1_000_000_000u64;
        let session = AutoInviteSession {
            group_id: GRP.into(),
            group_name: "Orbiters Crew".into(),
            account_id: ME.into(),
            started_at_s: (started_ms / 1000) as i64,
            until_ms: started_ms + AUTO_INVITE_MS,
            handled_requests: ["not_done".into()].into_iter().collect(),
            sent_count: 0,
        };
        let req = |id: &str, from: &str, kind: InviteKind, at: i64| Invite {
            id: id.into(),
            kind,
            from_id: from.into(),
            from_name: "Kite".into(),
            from_icon: String::new(),
            place: None,
            message: String::new(),
            received_at: at,
            photo: None,
        };
        let now_ms = started_ms + 60_000;
        let at_s = (now_ms / 1000) as i64;
        assert!(should_auto_invite(&session, &req("not_new", OTHER, InviteKind::Request, at_s), now_ms));
        assert!(!should_auto_invite(&session, &req("not_done", OTHER, InviteKind::Request, at_s), now_ms), "already handled");
        assert!(!should_auto_invite(&session, &req("not_inv", OTHER, InviteKind::Invite, at_s), now_ms), "not a request");
        assert!(!should_auto_invite(&session, &req("not_me", ME, InviteKind::Request, at_s), now_ms), "own request");
        assert!(!should_auto_invite(&session, &req("not_old", OTHER, InviteKind::Request, session.started_at_s - 60), now_ms), "predates post");
        assert!(!should_auto_invite(&session, &req("not_late", OTHER, InviteKind::Request, at_s), session.until_ms), "window expired");
        // It goes on, until its time is over, and for its own group and account only.
        assert!(auto_invite_still(&session, GRP, ME, now_ms));
        assert!(!auto_invite_still(&session, GRP, ME, session.until_ms), "over after 15 minutes");
        assert!(!auto_invite_still(&session, "grp_00000000-0000-4000-8000-0000000000bb", ME, now_ms), "another group's post");
        assert!(!auto_invite_still(&session, GRP, OTHER, now_ms), "another account");
    }

    #[test]
    fn want_to_play_notifications_repeat_at_most_once_per_day_per_sender() {
        let t0 = 1_700_000_000i64;
        assert!(should_notify_want_to_play(None, t0));
        assert!(!should_notify_want_to_play(Some(t0), t0 + 3600));
        assert!(!should_notify_want_to_play(Some(t0), t0 + WANT_TO_PLAY_NOTIFY_COOLDOWN_SECS - 1));
        assert!(should_notify_want_to_play(Some(t0), t0 + WANT_TO_PLAY_NOTIFY_COOLDOWN_SECS));
    }

    #[test]
    fn an_unmarked_notification_is_a_group_photo_when_the_groups_fresh_post_ends_with_the_marker() {
        let now = 1_800_000_000i64;
        let at = |secs_ago: i64| {
            Some(time::OffsetDateTime::from_unix_timestamp(now - secs_ago).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap())
        };
        let post = |id: &str, text: &str, author: &str, ago: i64| orbiters_core::groups::Post {
            id: id.into(),
            title: "Group shot".into(),
            text: text.into(),
            author_id: author.into(),
            created_at: at(ago),
            ..Default::default()
        };
        let posts = vec![
            post("old", "Old one [Group photo]", HOST, 3_600),
            post("plain", "Just news", HOST, 30),
            post("mine", "Mine [Group photo]", ME, 20),
            post("new", "Meet at the plaza! [Group photo]", HOST, 60),
        ];
        assert_eq!(marked_post(&posts, now, ME).map(|p| p.id.as_str()), Some("new"), "the fresh marked post of someone else");
        assert!(marked_post(&posts[..3], now, ME).is_none(), "an old marked post, a plain one or one's own are not it");
    }
}
