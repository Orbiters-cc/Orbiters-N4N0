//! The launcher's calls (REQUEST10): friends with everything VRChat says about them, favourite friend groups, profiles,
//! notifications, invite requests, boops, the pipeline's token. Paths and bodies from the community OpenAPI spec
//! (vrchatapi/specification, 2026-11-10): `getFriends`, `getFavoriteGroups`, `getFavorites`, `getPublicProfile`, `getUser`,
//! `getMutuals`, `getNotifications`, `getNotificationV2s`, `deleteNotification` (hide), `requestInvite`, `boop`,
//! `verifyAuthToken`, `getInventoryTemplate`; for the account's own profile on Home (REQUEST15 7b) `updateUser` (status and
//! its text), `updateProfile` (bio, icon, banner), `getPublicProfile` with `asSelf`, `getFiles` (icons, gallery). Every request goes through the client's pacing (one a second per family) and
//! its 429 back-off; the answers are read by [`crate::launcher_feed`].
use super::through::deed::Deed;
use super::through::Outcome;
use super::*;
use serde_json::Value;

fn json(body: &[u8]) -> Result<Value> {
    serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)
}

fn list(body: &[u8]) -> Result<Vec<Value>> {
    match json(body)? {
        Value::Array(items) => Ok(items),
        _ => Err(Error::InvalidResponse),
    }
}

/// What the pages of `path` (by their offset) list, `most` of them at most.
fn listed(asks: &mut impl Asks, family: &'static str, most: usize, path: impl Fn(usize) -> String) -> Result<Vec<Value>> {
    let mut all = Vec::new();
    pages(asks, family, most, |page| path(page * PAGE), |body| {
        let items = list(body)?;
        let n = items.len();
        all.extend(items);
        Ok(n)
    })?;
    Ok(all)
}

impl Client {
    /// One page (up to 100) of the friends, as VRChat's `LimitedUserFriend`s: `offline=false` gives those in the game
    /// and on the website, `offline=true` the others. The caller pages (`offset` += 100 while a page is full); the
    /// client's pacing spaces the pages a second apart.
    pub fn friends_page(&mut self, offline: bool, offset: usize) -> Result<Vec<Value>> {
        self.authenticated()?;
        let r = self.get("friends", &format!("/auth/user/friends?offline={offline}&n=100&offset={offset}"))?;
        list(&r.body)
    }

    /// The account itself (`/auth/user`, the `CurrentUser`), raw.
    pub fn current_user_value(&mut self) -> Result<Value> {
        self.authenticated()?;
        let r = self.get("auth", "/auth/user")?;
        let account = json(&r.body)?;
        note_account(&account);
        Ok(account)
    }

    /// The account's favourite groups of every kind (`/favorite/groups`); [`crate::launcher_feed::favourite_groups`] keeps
    /// the friend ones.
    pub fn favourite_groups_value(&mut self) -> Result<Value> {
        self.authenticated()?;
        let r = self.get("favorites", "/favorite/groups?type=friend&n=50")?;
        json(&r.body)
    }

    /// The account's favourite friends with their groups (`/favorites?type=friend`), every page.
    pub fn favourite_friends_value(asks: &mut impl Asks) -> Result<Value> {
        listed(asks, "favorites", 10, |offset| format!("/favorites?type=friend&n=100&offset={offset}")).map(Value::Array)
    }

    /// `/profile/{id}` (`getPublicProfile`): bio, links, languages, badges, banner, decorations.
    pub fn public_profile(&mut self, id: &str) -> Result<Value> {
        self.authenticated()?;
        let r = self.get("users", &format!("/profile/{}", encode(id)))?;
        json(&r.body)
    }

    /// `/users/{id}` (`getUser`): note, date joined, last seen.
    pub fn user_value(&mut self, id: &str) -> Result<Value> {
        self.authenticated()?;
        let r = self.get("users", &format!("/users/{}", encode(id)))?;
        json(&r.body)
    }

    /// `/users/{id}/mutuals` (`getMutuals`): friends and groups in common.
    pub fn mutuals(&mut self, id: &str) -> Result<(u32, u32)> {
        self.authenticated()?;
        let r = self.get("users", &format!("/users/{}/mutuals", encode(id)))?;
        let v = json(&r.body)?;
        let n = |k: &str| v.get(k).and_then(Value::as_u64).map(|n| n.min(u32::MAX as u64) as u32).ok_or(Error::InvalidResponse);
        Ok((n("friends")?, n("groups")?))
    }

    /// The (v1) notifications not hidden: invites, invite requests, friend requests (`getNotifications`). Up to three
    /// pages: on an account with many friend requests waiting, the first hundred can all be those (seen 2026-11-18).
    pub fn notifications(asks: &mut impl Asks) -> Result<Vec<Value>> {
        listed(asks, "notifications", 3, |offset| format!("/auth/user/notifications?hidden=false&n=100&offset={offset}"))
    }

    /// The newer notifications: boops among them (`getNotificationV2s`, `/notifications`).
    pub fn notifications_v2(&mut self) -> Result<Vec<Value>> {
        self.authenticated()?;
        let r = self.get("notifications", "/notifications?limit=100")?;
        list(&r.body)
    }

    /// Hides a (v1) notification at VRChat: what declining an invite or an invite request here does. Nothing is sent to
    /// the sender.
    pub fn hide_notification(&mut self, id: &str) -> Result<()> {
        self.authenticated()?;
        self.request("notifications", "PUT", format!("{BASE}/auth/user/notifications/{}/hide", encode(id)), None, None).map(drop)
    }

    /// Asks `user` for an invite (`requestInvite`, `POST /requestInvite/{userId}`, body `RequestInviteRequest` with no
    /// message slot).
    pub fn request_invite(&mut self, user: &str) -> Result<()> {
        self.authenticated()?;
        if !crate::vrchat_accounts::is_user_id(user) {
            return Err(Error::NotFound);
        }
        self.request("invites", "POST", format!("{BASE}/requestInvite/{}", encode(user)), None, Some("{}".into())).map(drop)
    }

    /// Every note the account wrote about someone (`getUserNotes`, `GET /userNotes`, pages of 100): whom, and what. The friends
    /// pages have none of them ([`Client::friends_page`]).
    pub fn user_notes(&mut self) -> Result<Vec<(String, String)>> {
        self.authenticated()?;
        let notes = listed(self, "users", NOTES_MOST, |offset| format!("/userNotes?n={PAGE}&offset={offset}"))?;
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        Ok(notes.iter().map(|n| (text(n, "targetUserId"), text(n, "note"))).filter(|(id, _)| crate::vrchat_accounts::is_user_id(id)).collect())
    }

    /// Writes the account's own note about `user` (`updateUserNote`, `POST /userNotes`, body `UpdateUserNoteRequest`); an empty
    /// one takes it away.
    pub fn write_note(&mut self, user: &str, note: &str) -> Result<()> {
        self.authenticated()?;
        if !crate::vrchat_accounts::is_user_id(user) || note.chars().count() > crate::launcher::NOTE_MAX {
            return Err(Error::NotFound);
        }
        self.request("users", "POST", format!("{BASE}/userNotes"), None, Some(note_body(user, note))).map(drop)
    }

    /// Boops `user` (`boop`, `POST /users/{userId}/boop`, body `BoopRequest`): with one of VRChat's default emojis
    /// (`emojiId`), or a plain boop (an empty body).
    pub fn boop(&mut self, user: &str, emoji: Option<&str>) -> Result<()> {
        self.authenticated()?;
        if !crate::vrchat_accounts::is_user_id(user) {
            return Err(Error::NotFound);
        }
        let body = boop_body(emoji)?;
        self.request("invites", "POST", format!("{BASE}/users/{}/boop", encode(user)), None, Some(body)).map(drop)
    }

    /// Invites `user` to the instance `location` (`wrld_…:…`) the account is in (`inviteUser`, `POST /invite/{userId}`, body
    /// `InviteRequest`: `instanceId`, and `messageSlot` for one of the account's saved invite messages).
    pub fn invite(&mut self, user: &str, location: &str, slot: Option<u8>) -> Result<()> {
        self.authenticated()?;
        if !crate::vrchat_accounts::is_user_id(user) {
            return Err(Error::NotFound);
        }
        let body = invite_body(location, slot)?;
        self.request("invites", "POST", format!("{BASE}/invite/{}", encode(user)), None, Some(body)).map(drop)
    }

    /// [`Client::request_invite`] with one of the account's saved request messages (`requestSlot`).
    pub fn request_invite_saying(&mut self, user: &str, slot: u8) -> Result<()> {
        self.authenticated()?;
        if !crate::vrchat_accounts::is_user_id(user) || slot >= SLOTS {
            return Err(Error::NotFound);
        }
        let body = serde_json::json!({ "requestSlot": slot }).to_string();
        self.request("invites", "POST", format!("{BASE}/requestInvite/{}", encode(user)), None, Some(body)).map(drop)
    }

    /// [`Client::invite`] with a picture (`inviteUserWithPhoto`, `POST /invite/{userId}/photo`, a `multipart/form-data` of
    /// `data`: the `InviteRequest` as JSON text, and `image`: one PNG). VRChat takes one picture per invite, and only from an
    /// account with VRChat Plus. `png` is sent as it is: the app made it (re-encoded, metadata gone) before.
    pub fn invite_with_photo(&mut self, user: &str, location: &str, slot: Option<u8>, png: Vec<u8>) -> Result<()> {
        self.authenticated()?;
        if !crate::vrchat_accounts::is_user_id(user) || !png.starts_with(PNG_SIGNATURE) {
            return Err(Error::NotFound);
        }
        let form = photo_form(invite_body(location, slot)?, png);
        self.request_with("invites", "POST", format!("{BASE}/invite/{}/photo", encode(user)), None, None, Some(form), &[], None).map(drop)
    }

    /// [`Client::request_invite_saying`] (or without a message) with a picture (`requestInviteWithPhoto`, `POST
    /// /requestInvite/{userId}/photo`, `data`: the `RequestInviteRequest`, `image`: one PNG), as [`Client::invite_with_photo`].
    pub fn request_invite_with_photo(&mut self, user: &str, slot: Option<u8>, png: Vec<u8>) -> Result<()> {
        self.authenticated()?;
        if !crate::vrchat_accounts::is_user_id(user) || slot.is_some_and(|s| s >= SLOTS) || !png.starts_with(PNG_SIGNATURE) {
            return Err(Error::NotFound);
        }
        let data = match slot {
            Some(slot) => serde_json::json!({ "requestSlot": slot }).to_string(),
            None => "{}".into(),
        };
        self.request_with("invites", "POST", format!("{BASE}/requestInvite/{}/photo", encode(user)), None, None, Some(photo_form(data, png)), &[], None).map(drop)
    }

    /// The account's own saved messages of a kind (`getInviteMessages`, `GET /message/{userId}/{messageType}`): twelve
    /// `InviteMessage`s, each with its slot, its text and how long until it may change again.
    pub fn saved_messages(&mut self, kind: MessageKind) -> Result<Vec<SavedMessage>> {
        self.authenticated()?;
        let me = self.own_id()?;
        let r = self.get("invites", &format!("/message/{}/{}", encode(&me), kind.path()))?;
        Ok(list(&r.body)?.iter().filter_map(SavedMessage::of).collect())
    }

    /// Writes `text` into the account's own saved message `slot` of a kind (`updateInviteMessage`, `PUT
    /// /message/{userId}/{messageType}/{slot}`, body `UpdateInviteMessageRequest`); VRChat lets each slot change once an hour.
    pub fn write_saved_message(&mut self, kind: MessageKind, slot: u8, text: &str) -> Result<Vec<SavedMessage>> {
        self.write_saved_message_if(kind, slot, text, None)
    }

    fn write_saved_message_if(&mut self, kind: MessageKind, slot: u8, text: &str, leave: Option<Leave>) -> Result<Vec<SavedMessage>> {
        self.authenticated()?;
        let me = self.own_id()?;
        if slot >= SLOTS || text.trim().is_empty() || text.chars().count() > crate::social::MESSAGE_MAX {
            return Err(Error::NotFound);
        }
        let body = serde_json::json!({ "message": text }).to_string();
        let r = self.request_with("invites", "PUT", format!("{BASE}/message/{}/{}/{slot}", encode(&me), kind.path()), None, Some(body), None, &[], leave)?;
        Ok(list(&r.body)?.iter().filter_map(SavedMessage::of).collect())
    }

    /// The saved message of `kind` that says `text`: as VRChat has them now, one that does already, else one it is written into
    /// first, and says it by VRChat's own answer. Whatever goes wrong here, the message it is for was not sent. `wrote` hears
    /// what became of the one written over.
    ///
    /// Only under [`words_turn`], held until that message went: another of the same moment would write over it. (Changed in
    /// VRChat itself in the second between, it says that: docs/devices-sync.md.)
    pub(super) fn slot_saying(&mut self, kind: MessageKind, text: &str, leave: Option<Leave>, wrote: &mut dyn FnMut(&Outcome)) -> Result<u8> {
        match choose_slot(&self.saved_messages(kind)?, text) {
            Slot::Use(slot) => Ok(slot),
            Slot::Write(slot) => {
                self.went = false;
                let written = self.write_saved_message_if(kind, slot, text, leave);
                wrote(&match &written {
                    Ok(_) => Outcome::Done { status: 200, body: String::new() },
                    Err(Error::RateLimited(_) | Error::Refused(..) | Error::NotFound) => Outcome::Never,
                    Err(_) if self.went => Outcome::Unknown,
                    Err(_) => Outcome::Never,
                });
                match written {
                    Ok(now) if now.iter().any(|m| m.slot == slot && m.text.trim() == text.trim()) => Ok(slot),
                    // It says something else, or whether it says it is not known: nothing is sent with that.
                    Ok(_) | Err(Error::OutcomeUnknown) => Err(Error::Unavailable),
                    Err(e) => Err(e),
                }
            }
            Slot::Wait(minutes) => Err(Error::MessagesWait(minutes)),
        }
    }

    /// [`Client::invite`] saying `text`, with a picture when there is one ([`Client::invite_with_photo`]). The words go, and not a
    /// saved message's place: whichever computer has the session finds the place by the list as it is then.
    pub fn invite_saying(&mut self, user: &str, location: &str, text: &str, png: Option<Vec<u8>>) -> Result<()> {
        let deed = Deed::Invite { user: user.into(), location: location.into(), words: Some(text.into()) };
        self.saying(deed, MessageKind::Invite, text, png, |c, slot, png| match png {
            Some(png) => c.invite_with_photo(user, location, Some(slot), png),
            None => c.invite(user, location, Some(slot)),
        })
    }

    /// [`Client::request_invite`] saying `text`, as [`Client::invite_saying`].
    pub fn request_invite_with(&mut self, user: &str, text: &str, png: Option<Vec<u8>>) -> Result<()> {
        let deed = Deed::RequestInvite { user: user.into(), words: Some(text.into()) };
        self.saying(deed, MessageKind::Request, text, png, |c, slot, png| match png {
            Some(png) => c.request_invite_with_photo(user, Some(slot), png),
            None => c.request_invite_saying(user, slot),
        })
    }

    /// The invite, or the `request` for one, `notification` answered with `text`, as [`Client::invite_saying`].
    pub fn answer_saying(&mut self, notification: &str, request: bool, text: &str) -> Result<()> {
        let deed = Deed::AnswerInvite { notification: notification.into(), request, words: text.into() };
        let kind = if request { MessageKind::RequestAnswer } else { MessageKind::Answer };
        self.saying(deed, kind, text, None, |c, slot, _| c.answer_invite(notification, slot))
    }

    fn saying(&mut self, deed: Deed, kind: MessageKind, text: &str, png: Option<Vec<u8>>, send: impl FnOnce(&mut Self, u8, Option<Vec<u8>>) -> Result<()>) -> Result<()> {
        self.authenticated()?;
        if self.goes_through() {
            return self.does(deed, png);
        }
        let _turn = words_turn();
        let slot = self.slot_saying(kind, text, None, &mut |_| {})?;
        send(self, slot, png)
    }

    /// An inventory template's picture (`getInventoryTemplate`): what an `iconFrame` / `nameplateEffect` id is drawn
    /// with ([`decoration_picture`]); `NotFound` when it names none.
    pub fn inventory_template_picture(&mut self, id: &str) -> Result<String> {
        self.authenticated()?;
        let r = self.get("inventory", &format!("/inventory/template/{}", encode(id)))?;
        let v = json(&r.body)?;
        decoration_picture(&v).ok_or(Error::NotFound)
    }

    /// The same, whole ([`decoration`]): what a person's window draws it with.
    pub fn inventory_template_decoration(&mut self, id: &str) -> Result<crate::launcher::Decoration> {
        self.authenticated()?;
        let r = self.get("inventory", &format!("/inventory/template/{}", encode(id)))?;
        decoration(&json(&r.body)?).ok_or(Error::NotFound)
    }

    /// The account's own profile as it sees it (`getPublicProfile` with `asSelf=true`): bio, icon, banner type, colour
    /// and picture.
    pub fn own_profile(&mut self) -> Result<Value> {
        self.authenticated()?;
        let me = self.own_id()?;
        let r = self.get("users", &format!("/profile/{}?asSelf=true", encode(&me)))?;
        json(&r.body)
    }

    /// Changes the account's own status and / or its text (`updateUser`, `PUT /users/{userId}`, `UpdateUserRequest`:
    /// `status`, `statusDescription`). Returns VRChat's `CurrentUser`. Only ever the signed-in account's own.
    pub fn update_own_status(&mut self, status: Option<&str>, text: Option<&str>) -> Result<Value> {
        self.authenticated()?;
        let me = self.own_id()?;
        let body = own_status_body(status, text)?;
        let r = self.request("users", "PUT", format!("{BASE}/users/{}", encode(&me)), None, Some(body))?;
        json(&r.body)
    }

    /// Makes `world` (`wrld_…`) the account's home world (`updateUser`, `PUT /users/{userId}`, `homeLocation`).
    pub fn set_home_world(&mut self, world: &str) -> Result<()> {
        self.authenticated()?;
        let me = self.own_id()?;
        if !crate::vrchat_log::is_vrchat_id(world, "wrld_") {
            return Err(Error::NotFound);
        }
        let body = serde_json::json!({ "homeLocation": world }).to_string();
        self.request("users", "PUT", format!("{BASE}/users/{}", encode(&me)), None, Some(body)).map(drop)
    }

    /// Answers the invite or the invite request `notification` with one of the account's saved messages (`respondInvite`, `POST
    /// /invite/{notificationId}/response`, body `InviteResponse`: `responseSlot`, of the kind that answers it).
    pub fn answer_invite(&mut self, notification: &str, slot: u8) -> Result<()> {
        self.authenticated()?;
        if notification.is_empty() || slot >= SLOTS {
            return Err(Error::NotFound);
        }
        let body = serde_json::json!({ "responseSlot": slot }).to_string();
        self.request("invites", "POST", format!("{BASE}/invite/{}/response", encode(notification)), None, Some(body)).map(drop)
    }

    /// Changes the account's own profile (`updateProfile`, `PUT /profile/{userId}`, `UpdateProfileRequest`): `body` from
    /// [`own_profile_body`]. Returns VRChat's `PublicProfile`.
    pub fn update_own_profile(&mut self, body: &Value) -> Result<Value> {
        self.authenticated()?;
        let me = self.own_id()?;
        let r = self.request("users", "PUT", format!("{BASE}/profile/{}", encode(&me)), None, Some(body.to_string()))?;
        json(&r.body)
    }

    /// The account's own files of a tag (`getFiles`, `GET /files?tag=icon|gallery|emoji&n=100`): its VRC+ icons, its gallery,
    /// its uploaded emojis (batch 1215).
    pub fn own_files(&mut self, tag: &str) -> Result<Vec<Value>> {
        self.authenticated()?;
        if !matches!(tag, "icon" | "gallery" | "emoji") {
            return Err(Error::NotFound);
        }
        let r = self.get("files", &format!("/files?tag={tag}&n=100"))?;
        list(&r.body)
    }

    /// The account's own emojis of its inventory (`getInventory`, `GET /inventory?types=emoji&n=100`, batch 1215): the
    /// items of the answer's `data` (an `Inventory`); a bare list is taken too.
    pub fn inventory_emojis(&mut self) -> Result<Vec<Value>> {
        self.authenticated()?;
        let r = self.get("inventory", "/inventory?types=emoji&n=100")?;
        let v = json(&r.body)?;
        match v {
            Value::Array(items) => Ok(items),
            Value::Object(mut o) => match o.remove("data") {
                Some(Value::Array(items)) => Ok(items),
                _ => Err(Error::NotFound),
            },
            _ => Err(Error::NotFound),
        }
    }

    pub(super) fn own_id(&self) -> Result<String> {
        // The signed-in account's own id, as VRChat gave it at the sign-in (the path is encoded all the same).
        self.user.as_ref().map(|u| u.id.clone()).filter(|id| id.starts_with("usr_")).ok_or(Error::Unauthorized)
    }

    /// The token the pipeline takes (`verifyAuthToken`, `GET /auth`): `wss://pipeline.vrchat.cloud/?authToken=<token>`.
    /// Never logged or shown.
    pub fn pipeline_token(&mut self) -> Result<Secret> {
        self.authenticated()?;
        let r = self.get("auth", "/auth")?;
        let v = json(&r.body)?;
        let token = v.get("token").and_then(Value::as_str).filter(|t| !t.is_empty() && v.get("ok").and_then(Value::as_bool) != Some(false));
        token.map(|t| Secret(t.to_string())).ok_or(Error::Unauthorized)
    }
}

/// The picture a decoration (an icon frame, a nameplate) is drawn with, from its template: the `base` asset of its
/// `metadata.assets` (the still picture), else its `mainAnimation` (its first frame is drawn), as VRCX's `IconFrame` and
/// nameplate draw it. Never the template's `imageUrl`: that is the shop's preview, the decoration around a grey stand-in
/// person on a dark disc (a nameplate with grey stand-in lines), and drawn around a friend's picture it covered it with
/// that silhouette (REQUEST20).
pub fn decoration_picture(template: &Value) -> Option<String> {
    let assets = template.get("metadata")?.get("assets")?.as_array()?;
    ["base", "mainAnimation"].into_iter().find_map(|kind| {
        assets
            .iter()
            .filter(|a| a.get("type").and_then(Value::as_str) == Some(kind))
            .find_map(|a| a.get("url").and_then(Value::as_str).filter(|u| u.starts_with("https://")))
            .map(str::to_string)
    })
}

/// A decoration as its template says it (`metadata.assets`: `base`, `introAnimation`, `mainAnimation`; a nameplate's
/// `gradientStart` and `gradientEnd`), as [`decoration_picture`] chooses; assets of another type say nothing here. `None` when
/// nothing of it can be drawn.
pub fn decoration(template: &Value) -> Option<crate::launcher::Decoration> {
    let metadata = template.get("metadata")?;
    let of = |kind: &str| metadata.get("assets").and_then(Value::as_array).into_iter().flatten().find(|a| {
        a.get("type").and_then(Value::as_str) == Some(kind) && a.get("url").and_then(Value::as_str).is_some_and(|u| u.starts_with("https://"))
    });
    let url = |a: Option<&Value>| a.and_then(|a| a.get("url")).and_then(Value::as_str).unwrap_or_default().to_string();
    let intro = of("introAnimation");
    let colour = |key: &str| -> Option<[u8; 3]> {
        let hex = metadata.get(key)?.as_str()?.trim_start_matches('#');
        (hex.len() == 6 && hex.is_ascii()).then_some(())?;
        Some([u8::from_str_radix(&hex[0..2], 16).ok()?, u8::from_str_radix(&hex[2..4], 16).ok()?, u8::from_str_radix(&hex[4..6], 16).ok()?])
    };
    let mut found = crate::launcher::Decoration {
        still: url(of("base")),
        moving: url(of("mainAnimation")),
        intro: url(intro),
        intro_ms: intro.and_then(|a| a.get("totalDurationMs")).and_then(Value::as_f64).filter(|ms| (1.0..=60_000.0).contains(ms)).unwrap_or(0.0) as u32,
        colours: colour("gradientStart").zip(colour("gradientEnd")).map(|(a, b)| [a, b]),
    };
    // One played once is nothing without how long it lasts, nor without what comes after it.
    if found.intro_ms == 0 || found.moving.is_empty() {
        (found.intro, found.intro_ms) = (String::new(), 0);
    }
    (!found.still.is_empty() || !found.moving.is_empty() || found.colours.is_some()).then_some(found)
}

/// The body of a status change: only VRChat's own statuses a person picks, and a text of at most
/// [`crate::launcher::STATUS_TEXT_MAX`] characters.
pub fn own_status_body(status: Option<&str>, text: Option<&str>) -> Result<String> {
    let mut body = serde_json::Map::new();
    if let Some(status) = status {
        if !matches!(status, "join me" | "active" | "ask me" | "busy") {
            return Err(Error::NotFound);
        }
        body.insert("status".into(), Value::String(status.into()));
    }
    if let Some(text) = text {
        if text.chars().count() > crate::launcher::STATUS_TEXT_MAX {
            return Err(Error::NotFound);
        }
        body.insert("statusDescription".into(), Value::String(text.into()));
    }
    if body.is_empty() {
        return Err(Error::NotFound);
    }
    Ok(Value::Object(body).to_string())
}

/// The body of a profile change: a bio of at most [`crate::launcher::BIO_MAX`] characters, an icon of VRChat's own
/// files (or none: the avatar's picture), a banner (its type, its colour as six hex digits, a gallery picture).
pub fn own_profile_body(edit: &crate::launcher::ProfileEdit) -> Result<Value> {
    use crate::launcher::{BannerChoice, ProfileEdit};
    let vrchat_file = |url: &str| url.is_empty() || url.starts_with("https://api.vrchat.cloud/api/1/file/") && !url.contains(['"', ' ', '?', '#']);
    Ok(match edit {
        ProfileEdit::Bio(bio) if bio.chars().count() <= crate::launcher::BIO_MAX => serde_json::json!({ "bio": bio }),
        ProfileEdit::Picture(url) if vrchat_file(url) => serde_json::json!({ "userIcon": url }),
        ProfileEdit::Banner { choice: BannerChoice::Colour, colour: Some([r, g, b]), .. } => serde_json::json!({ "bannerType": "color", "bannerColor": format!("{r:02x}{g:02x}{b:02x}") }),
        ProfileEdit::Banner { choice: BannerChoice::Avatar, .. } => serde_json::json!({ "bannerType": "avatarBanner" }),
        ProfileEdit::Banner { choice: BannerChoice::Custom, custom, .. } if !custom.is_empty() && vrchat_file(custom) => serde_json::json!({ "bannerType": "customImage", "bannerCustomUrl": custom }),
        _ => return Err(Error::NotFound),
    })
}

/// The saved messages of a kind VRChat keeps for an account.
pub const SLOTS: u8 = 12;

/// Which of an account's saved messages: those an invite carries, those an invite request carries, and those that answer the one or the
/// other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MessageKind {
    Invite,
    Request,
    Answer,
    RequestAnswer,
}

impl MessageKind {
    pub(crate) fn path(self) -> &'static str {
        match self {
            MessageKind::Invite => "message",
            MessageKind::Request => "request",
            MessageKind::Answer => "response",
            MessageKind::RequestAnswer => "requestResponse",
        }
    }
}

/// One of the account's saved messages.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedMessage {
    pub slot: u8,
    pub text: String,
    /// Minutes until VRChat lets it change again (0: now).
    pub cooldown_minutes: u32,
    /// VRChat says it can be changed at all.
    pub can_change: bool,
}

impl SavedMessage {
    fn of(v: &Value) -> Option<Self> {
        let slot = v.get("slot")?.as_u64().filter(|s| *s < SLOTS as u64)? as u8;
        Some(SavedMessage {
            slot,
            text: v.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
            cooldown_minutes: v.get("remainingCooldownMinutes").and_then(Value::as_u64).unwrap_or(0).min(u32::MAX as u64) as u32,
            can_change: v.get("canBeUpdated").and_then(Value::as_bool).unwrap_or(true),
        })
    }
}

/// How a message goes with an invite or a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// A saved message says it already.
    Use(u8),
    /// It is written into this saved message first (the one changed longest ago of those VRChat lets change now).
    Write(u8),
    /// Every saved message changed within the hour: the soonest may change in this many minutes.
    Wait(u32),
}

/// Finding a saved message for some words, writing it and sending it: one at a time, whoever asked for it (a person here, or
/// another of their computers).
pub(super) fn words_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.locked()
}

/// Where `text` goes among the account's saved messages: one that says it already, else the last one VRChat lets change
/// now (the first ones are the ones people pick in the game, VRChat's defaults among them), else how long to wait.
pub fn choose_slot(saved: &[SavedMessage], text: &str) -> Slot {
    let text = text.trim();
    if let Some(m) = saved.iter().find(|m| m.text.trim() == text) {
        return Slot::Use(m.slot);
    }
    if let Some(m) = saved.iter().filter(|m| m.can_change && m.cooldown_minutes == 0).max_by_key(|m| m.slot) {
        return Slot::Write(m.slot);
    }
    Slot::Wait(saved.iter().filter(|m| m.can_change).map(|m| m.cooldown_minutes).min().unwrap_or(60).max(1))
}

/// The body of an invite: the instance VRChat's link names (`wrld_…:…`), and a saved message's slot.
pub fn invite_body(location: &str, slot: Option<u8>) -> Result<String> {
    let Some((world, instance)) = location.split_once(':') else { return Err(Error::NotFound) };
    if !crate::vrchat_launch::is_destination(world, instance) || slot.is_some_and(|s| s >= SLOTS) {
        return Err(Error::NotFound);
    }
    let mut body = serde_json::json!({ "instanceId": location });
    if let Some(slot) = slot {
        body["messageSlot"] = slot.into();
    }
    Ok(body.to_string())
}

/// What every PNG starts with: a photo invite's picture is one (the app re-encodes whatever was chosen).
pub const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The form of a photo invite: its request as JSON text in `data`, the picture in `image` (as VRChat's own clients send it).
fn photo_form(data: String, png: Vec<u8>) -> Form {
    Form { fields: vec![("data", data)], file_field: "image", file_name: "image.png", mime: "image/png", bytes: png }
}

/// The notes read at most (VRChat keeps one for anyone ever written about, friends or not).
const NOTES_MOST: usize = 5_000;

/// A note's body (`UpdateUserNoteRequest`).
pub fn note_body(user: &str, note: &str) -> String {
    serde_json::json!({ "targetUserId": user, "note": note }).to_string()
}

/// The boop's body (`BoopRequest`): VRChat's default emoji ids (`default_…`, `DefaultEmojiID`) as `emojiId`; an emoji the
/// account uploaded (`file_…@version`, batch 1215) as `emojiId` and `emojiVersion`; one of its inventory (`inv_…`) as
/// `inventoryItemId` alone. No emoji, `{}`; anything else is refused before it leaves.
pub fn boop_body(emoji: Option<&str>) -> Result<String> {
    let id_part = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    match emoji {
        None => Ok("{}".into()),
        Some(e) if e.starts_with("default_") && e.len() <= 64 && e.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') => Ok(serde_json::json!({ "emojiId": e }).to_string()),
        Some(e) if e.starts_with("file_") => {
            let (file, version) = e.split_once('@').ok_or(Error::NotFound)?;
            let version: u32 = version.parse().ok().filter(|v| *v > 0 && version.bytes().all(|b| b.is_ascii_digit())).ok_or(Error::NotFound)?;
            if !id_part(&file["file_".len()..]) {
                return Err(Error::NotFound);
            }
            Ok(serde_json::json!({ "emojiId": file, "emojiVersion": version }).to_string())
        }
        Some(e) if e.strip_prefix("inv_").is_some_and(id_part) => Ok(serde_json::json!({ "inventoryItemId": e }).to_string()),
        Some(_) => Err(Error::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Recorded {
        answers: Mutex<VecDeque<(u16, String)>>,
        seen: Arc<Mutex<Vec<(String, String, Option<String>)>>>,
    }
    impl Transport for Recorded {
        fn send(&self, r: Request) -> Result<Response> {
            // A form is recorded as what it holds: its text fields, and its file's field, name, type and size.
            let form = r.form.as_ref().map(|f| {
                let fields: Vec<String> = f.fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
                format!("{} {}={} {} {} bytes", fields.join(" "), f.file_field, f.file_name, f.mime, f.bytes.len())
            });
            self.seen.lock().unwrap().push((r.method.to_string(), r.url, r.body.or(form)));
            let (status, body) = self.answers.lock().unwrap().pop_front().expect("unexpected HTTP request");
            Ok(Response { status, body: body.into_bytes(), cookies: vec![], retry_after: Some("7".into()), location: None })
        }
    }
    fn client(answers: &[(u16, &str)]) -> (Client, Arc<Mutex<Vec<(String, String, Option<String>)>>>) {
        let seen = Arc::new(Mutex::new(vec![]));
        let mut c = Client::new(Arc::new(Gate::for_duration(Duration::from_secs(3600))));
        c.transport = Arc::new(Recorded { answers: Mutex::new(answers.iter().map(|(s, b)| (*s, b.to_string())).collect()), seen: seen.clone() });
        c.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
        c.store = None;
        c.user = Some(User { id: "usr_test".into(), ..Default::default() });
        c.cookies.auth = "recorded".into();
        (c, seen)
    }
    const A: &str = "usr_00000000-0000-4000-8000-000000000001";

    #[test]
    fn reads_go_to_the_specs_paths() {
        let (mut c, seen) = client(&[
            (200, r#"[{"id":"usr_00000000-0000-4000-8000-000000000001","displayName":"N"}]"#),
            (200, r#"{"id":"usr_test","displayName":"Me"}"#),
            (200, r#"[{"name":"group_0","displayName":"best","type":"friend"}]"#),
            (200, r#"[{"type":"friend","favoriteId":"usr_00000000-0000-4000-8000-000000000001","tags":["group_0"]}]"#),
            (200, r#"{"bio":"hi"}"#),
            (200, r#"{"note":"n"}"#),
            (200, r#"{"friends":3,"groups":1}"#),
            (200, r#"[]"#),
            (200, r#"[]"#),
            (200, r#"{"id":"invt_1","imageUrl":"https://api.vrchat.cloud/preview","metadata":{"assets":[{"type":"mainAnimation","url":"https://api.vrchat.cloud/moving"},{"type":"base","url":"https://api.vrchat.cloud/plate"}]}}"#),
            (200, r#"{"ok":true,"token":"authcookie_x"}"#),
        ]);
        assert_eq!(c.friends_page(false, 0).unwrap().len(), 1);
        assert_eq!(c.current_user_value().unwrap()["displayName"], "Me");
        assert!(c.favourite_groups_value().unwrap().is_array());
        assert_eq!(Client::favourite_friends_value(&mut c).unwrap().as_array().unwrap().len(), 1);
        assert_eq!(c.public_profile(A).unwrap()["bio"], "hi");
        assert_eq!(c.user_value(A).unwrap()["note"], "n");
        assert_eq!(c.mutuals(A).unwrap(), (3, 1));
        assert!(Client::notifications(&mut c).unwrap().is_empty());
        assert!(c.notifications_v2().unwrap().is_empty());
        assert_eq!(c.inventory_template_picture("invt_1").unwrap(), "https://api.vrchat.cloud/plate");
        assert_eq!(c.pipeline_token().unwrap().0, "authcookie_x");
        let paths: Vec<String> = seen.lock().unwrap().iter().map(|(m, u, _)| format!("{m} {}", u.trim_start_matches(BASE))).collect();
        assert_eq!(
            paths,
            [
                "GET /auth/user/friends?offline=false&n=100&offset=0",
                "GET /auth/user",
                "GET /favorite/groups?type=friend&n=50",
                "GET /favorites?type=friend&n=100&offset=0",
                &format!("GET /profile/{A}"),
                &format!("GET /users/{A}"),
                &format!("GET /users/{A}/mutuals"),
                "GET /auth/user/notifications?hidden=false&n=100&offset=0",
                "GET /notifications?limit=100",
                "GET /inventory/template/invt_1",
                "GET /auth",
            ]
        );
    }

    /// The notes come in pages of their own, and one is written with the spec's body.
    #[test]
    fn notes_are_read_page_by_page_and_written_one_by_one() {
        let page: Vec<Value> = (0..PAGE).map(|n| serde_json::json!({ "id": format!("unt_{n}"), "targetUserId": A, "note": format!("note {n}") })).collect();
        let (mut c, seen) = client(&[
            (200, &Value::from(page).to_string()),
            (200, r#"[{"id":"unt_x","targetUserId":"usr_00000000-0000-4000-8000-000000000001","note":""},{"targetUserId":"../x","note":"no id"}]"#),
            (200, "{}"),
        ]);
        let notes = c.user_notes().unwrap();
        assert_eq!((notes.len(), notes[3].clone(), notes[PAGE].1.as_str()), (PAGE + 1, (A.to_string(), "note 3".to_string()), ""));
        c.write_note(A, "met at a \"meetup\"").unwrap();
        assert!(c.write_note("../logout", "x").is_err() && c.write_note(A, &"x".repeat(crate::launcher::NOTE_MAX + 1)).is_err());
        let seen = seen.lock().unwrap();
        let paths: Vec<String> = seen.iter().map(|(m, u, _)| format!("{m} {}", u.trim_start_matches(BASE))).collect();
        assert_eq!(paths, ["GET /userNotes?n=100&offset=0", "GET /userNotes?n=100&offset=100", "POST /userNotes"], "nothing left for what is no one's id or too long");
        assert!(format!("{:?}", seen[2].2).contains("targetUserId"));
    }

    #[test]
    fn a_decoration_is_drawn_with_its_asset_never_with_the_shops_preview() {
        use serde_json::json;
        let asset = |kind: &str, url: &str| json!({"type": kind, "url": url, "fileId": "file_x"});
        let template = |assets: Value| json!({"id": "invt_1", "itemType": "iconFrame", "imageUrl": "https://api.vrchat.cloud/api/1/file/file_preview/1/file", "metadata": {"assets": assets}});
        let base = "https://api.vrchat.cloud/api/1/file/file_base/1/file";
        let moving = "https://api.vrchat.cloud/api/1/file/file_moving/1/file";
        assert_eq!(decoration_picture(&template(json!([asset("introAnimation", "https://x/intro"), asset("mainAnimation", moving), asset("base", base)]))).as_deref(), Some(base));
        assert_eq!(decoration_picture(&template(json!([asset("mainAnimation", moving)]))).as_deref(), Some(moving), "a moving one only: its first frame");
        assert_eq!(decoration_picture(&template(json!([asset("base", "http://insecure/base")]))), None);
        assert_eq!(decoration_picture(&template(json!([]))), None, "no asset: nothing drawn, not the preview");
        assert_eq!(decoration_picture(&json!({"imageUrl": "https://api.vrchat.cloud/api/1/file/file_preview/1/file"})), None);
    }

    #[test]
    fn a_decoration_says_how_it_moves_and_its_colours() {
        use serde_json::json;
        let asset = |kind: &str| json!({"type": kind, "url": format!("https://api.vrchat.cloud/{kind}"), "frameCount": 24, "framesPerSecond": 12, "totalDurationMs": 2000});
        let whole = decoration(&json!({"metadata": {"gradientStart": "102030", "gradientEnd": "#a0B0c0", "assets": [asset("base"), asset("introAnimation"), asset("mainAnimation"), asset("sparkles")]}})).unwrap();
        assert_eq!((whole.still.as_str(), whole.moving.as_str(), whole.intro.as_str(), whole.intro_ms), ("https://api.vrchat.cloud/base", "https://api.vrchat.cloud/mainAnimation", "https://api.vrchat.cloud/introAnimation", 2000));
        assert_eq!(whole.colours, Some([[0x10, 0x20, 0x30], [0xa0, 0xb0, 0xc0]]));
        // What plays once has something to go on to; a colour that is none says nothing; nothing to draw is nothing.
        let once = decoration(&json!({"metadata": {"gradientStart": "red", "gradientEnd": "a0b0c0", "assets": [asset("base"), asset("introAnimation")]}})).unwrap();
        assert_eq!((once.intro.as_str(), once.colours), ("", None));
        assert_eq!(decoration(&json!({"metadata": {"assets": [asset("sparkles")]}})), None);
        assert_eq!(decoration(&json!({"imageUrl": "https://api.vrchat.cloud/preview"})), None);
    }

    #[test]
    fn invites_and_messages_go_to_the_specs_paths_with_the_specs_bodies() {
        let world = "wrld_11111111-1111-1111-1111-111111111111";
        let place = format!("{world}:12345~hidden(usr_test)~region(eu)");
        let place = place.as_str();
        let done = r#"{"success":{"message":"ok"}}"#;
        let saved = r#"[{"slot":0,"message":"Come hang out","remainingCooldownMinutes":0,"canBeUpdated":true},{"slot":11,"message":"old","remainingCooldownMinutes":12,"canBeUpdated":true}]"#;
        let (mut c, seen) = client(&[
            (200, "{}"),
            (200, "{}"),
            (200, "{}"),
            (200, saved),
            (200, saved),
            (200, r#"{"id":"not_1","type":"requestInvite"}"#),
            (200, done),
            (200, "{}"),
            (200, done),
            (200, "[]"),
            (200, "[]"),
            (200, "{}"),
            (200, "{}"),
        ]);
        c.invite(A, place, Some(3)).unwrap();
        c.invite(A, place, None).unwrap();
        c.request_invite_saying(A, 11).unwrap();
        let got = c.saved_messages(MessageKind::Request).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!((got[1].slot, got[1].cooldown_minutes), (11, 12));
        c.write_saved_message(MessageKind::Invite, 11, "see you there").unwrap();
        assert!(c.invite(A, "not a place", None).is_err(), "nothing sent for a text that is no instance");
        assert!(c.write_saved_message(MessageKind::Invite, 12, "x").is_err());
        assert!(c.write_saved_message(MessageKind::Invite, 1, &"x".repeat(65)).is_err());
        c.request_invite(A).unwrap();
        c.boop(A, None).unwrap();
        c.boop(A, Some("default_heart")).unwrap();
        c.hide_notification("not_1").unwrap();
        c.saved_messages(MessageKind::Answer).unwrap();
        c.saved_messages(MessageKind::RequestAnswer).unwrap();
        c.answer_invite("not_1", 11).unwrap();
        c.set_home_world(world).unwrap();
        assert!(c.answer_invite("", 1).is_err() && c.answer_invite("not_1", 12).is_err() && c.set_home_world("wrld_x/../me").is_err(), "nothing sent");
        let seen = seen.lock().unwrap();
        let got: Vec<(String, String, Option<String>)> = seen.iter().map(|(m, u, b)| (m.clone(), u.trim_start_matches(BASE).to_string(), b.clone())).collect();
        assert_eq!(
            got,
            [
                ("POST".into(), format!("/invite/{A}"), Some(format!(r#"{{"instanceId":"{place}","messageSlot":3}}"#))),
                ("POST".into(), format!("/invite/{A}"), Some(format!(r#"{{"instanceId":"{place}"}}"#))),
                ("POST".into(), format!("/requestInvite/{A}"), Some(r#"{"requestSlot":11}"#.into())),
                ("GET".into(), "/message/usr_test/request".into(), None),
                ("PUT".into(), "/message/usr_test/message/11".into(), Some(r#"{"message":"see you there"}"#.into())),
                ("POST".into(), format!("/requestInvite/{A}"), Some("{}".into())),
                ("POST".into(), format!("/users/{A}/boop"), Some("{}".into())),
                ("POST".into(), format!("/users/{A}/boop"), Some(r#"{"emojiId":"default_heart"}"#.into())),
                ("PUT".into(), "/auth/user/notifications/not_1/hide".into(), None),
                ("GET".into(), "/message/usr_test/response".into(), None),
                ("GET".into(), "/message/usr_test/requestResponse".into(), None),
                ("POST".into(), "/invite/not_1/response".into(), Some(r#"{"responseSlot":11}"#.into())),
                ("PUT".into(), "/users/usr_test".into(), Some(format!(r#"{{"homeLocation":"{world}"}}"#))),
            ]
        );
    }

    #[test]
    fn photo_invites_go_to_the_specs_paths_as_a_form_of_data_and_one_png() {
        let place = "wrld_11111111-1111-1111-1111-111111111111:12345~hidden(usr_test)~region(eu)";
        let png = [PNG_SIGNATURE, b"rest"].concat();
        let (mut c, seen) = client(&[(200, "{}"), (200, "{}"), (200, "{}"), (400, r#"{"error":{"message":"That picture is too large","status_code":400}}"#)]);
        c.invite_with_photo(A, place, Some(2), png.clone()).unwrap();
        c.request_invite_with_photo(A, Some(11), png.clone()).unwrap();
        c.request_invite_with_photo(A, None, png.clone()).unwrap();
        assert!(c.request_invite_with_photo(A, Some(12), png.clone()).is_err(), "no slot past the twelfth");
        assert!(c.invite_with_photo(A, place, None, b"GIF89a".to_vec()).is_err(), "only a PNG goes");
        assert!(matches!(c.request_invite_with_photo(A, None, png.clone()), Err(Error::Refused(400, _))), "VRChat's refusal comes back as one");
        let seen = seen.lock().unwrap();
        let got: Vec<(String, String, Option<String>)> = seen.iter().map(|(m, u, b)| (m.clone(), u.trim_start_matches(BASE).to_string(), b.clone())).collect();
        let n = png.len();
        assert_eq!(
            got,
            [
                ("POST".into(), format!("/invite/{A}/photo"), Some(format!(r#"data={{"instanceId":"{place}","messageSlot":2}} image=image.png image/png {n} bytes"#))),
                ("POST".into(), format!("/requestInvite/{A}/photo"), Some(format!(r#"data={{"requestSlot":11}} image=image.png image/png {n} bytes"#))),
                ("POST".into(), format!("/requestInvite/{A}/photo"), Some(format!(r#"data={{}} image=image.png image/png {n} bytes"#))),
                ("POST".into(), format!("/requestInvite/{A}/photo"), Some(format!(r#"data={{}} image=image.png image/png {n} bytes"#))),
            ]
        );
    }

    #[test]
    fn a_form_names_its_file_field() {
        let (_, body) = photo_form("{}".into(), [PNG_SIGNATURE, b"x"].concat()).encode();
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"data\"\r\n\r\n{}\r\n"), "{text}");
        assert!(text.contains("name=\"image\"; filename=\"image.png\"\r\nContent-Type: image/png"), "{text}");
    }

    #[test]
    fn a_message_takes_the_saved_one_that_says_it_else_the_last_free_one() {
        let m = |slot: u8, text: &str, cooldown: u32| SavedMessage { slot, text: text.into(), cooldown_minutes: cooldown, can_change: true };
        let saved = vec![m(0, "Come hang out", 0), m(1, "Busy, later", 0), m(10, "x", 0), m(11, "y", 30)];
        assert_eq!(choose_slot(&saved, " Busy, later "), Slot::Use(1));
        assert_eq!(choose_slot(&saved, "new words"), Slot::Write(10), "the last that may change now, never the first ones first");
        let cooling = vec![m(0, "a", 40), m(1, "b", 5)];
        assert_eq!(choose_slot(&cooling, "new"), Slot::Wait(5));
        assert_eq!(choose_slot(&[], "new"), Slot::Wait(60));
    }

    #[test]
    fn the_own_profile_goes_to_the_specs_paths_with_the_specs_bodies() {
        use crate::launcher::{BannerChoice, ProfileEdit};
        let (mut c, seen) = client(&[
            (200, r#"{"id":"usr_test","bio":"hi","bannerType":"color"}"#),
            (200, r#"{"id":"usr_test","status":"busy","statusDescription":"in Unity"}"#),
            (200, r#"{"id":"usr_test","bio":"new"}"#),
            (200, r#"{"id":"usr_test"}"#),
            (200, r#"[{"id":"file_1","versions":[]}]"#),
        ]);
        assert_eq!(c.own_profile().unwrap()["bio"], "hi");
        assert_eq!(c.update_own_status(Some("busy"), Some("in Unity")).unwrap()["status"], "busy");
        assert_eq!(c.update_own_profile(&own_profile_body(&ProfileEdit::Bio("new".into())).unwrap()).unwrap()["bio"], "new");
        let banner = own_profile_body(&ProfileEdit::Banner { choice: BannerChoice::Colour, colour: Some([60, 201, 44]), custom: String::new() }).unwrap();
        c.update_own_profile(&banner).unwrap();
        assert_eq!(c.own_files("icon").unwrap().len(), 1);
        // A workspace build can enable serde_json's preserve_order. Compare the JSON records by field.
        let got: Vec<_> = seen.lock().unwrap().iter().map(|(m, u, b)| {
            (m.clone(), u.trim_start_matches(BASE).to_string(), b.as_deref().map(|b| serde_json::from_str::<Value>(b).unwrap()))
        }).collect();
        assert_eq!(
            got,
            [
                ("GET".into(), "/profile/usr_test?asSelf=true".into(), None),
                ("PUT".into(), "/users/usr_test".into(), Some(serde_json::json!({"status":"busy","statusDescription":"in Unity"}))),
                ("PUT".into(), "/profile/usr_test".into(), Some(serde_json::json!({"bio":"new"}))),
                ("PUT".into(), "/profile/usr_test".into(), Some(serde_json::json!({"bannerColor":"3cc92c","bannerType":"color"}))),
                ("GET".into(), "/files?tag=icon&n=100".into(), None),
            ]
        );
    }

    #[test]
    fn nothing_past_vrchats_limits_or_outside_its_files_is_sent() {
        use crate::launcher::{BannerChoice, ProfileEdit, BIO_MAX, STATUS_TEXT_MAX};
        let (mut c, seen) = client(&[]);
        assert_eq!(c.update_own_status(Some("offline"), None), Err(Error::NotFound), "not a status a person picks");
        assert_eq!(c.update_own_status(None, Some(&"x".repeat(STATUS_TEXT_MAX + 1))), Err(Error::NotFound));
        assert_eq!(c.update_own_status(None, None), Err(Error::NotFound));
        assert_eq!(c.own_files("../auth"), Err(Error::NotFound));
        assert!(seen.lock().unwrap().is_empty());
        assert!(own_status_body(None, Some(&"é".repeat(STATUS_TEXT_MAX))).is_ok(), "characters, not bytes");
        assert!(own_profile_body(&ProfileEdit::Bio("x".repeat(BIO_MAX + 1))).is_err());
        assert!(own_profile_body(&ProfileEdit::Picture("https://evil.example/x.png".into())).is_err());
        assert_eq!(own_profile_body(&ProfileEdit::Picture(String::new())).unwrap(), serde_json::json!({ "userIcon": "" }), "back to the avatar's picture");
        assert!(own_profile_body(&ProfileEdit::Banner { choice: BannerChoice::Custom, colour: None, custom: String::new() }).is_err());
        assert!(own_profile_body(&ProfileEdit::Banner { choice: BannerChoice::Colour, colour: None, custom: String::new() }).is_err());
    }

    /// Batch 1215: every kind of emoji `BoopRequest` names goes in its own fields, as the spec says.
    #[test]
    fn a_boop_carries_a_default_an_uploaded_or_an_inventory_emoji() {
        let body = |e: &str| serde_json::from_str::<Value>(&boop_body(Some(e)).unwrap()).unwrap();
        assert_eq!(body("default_thumbs_up"), serde_json::json!({ "emojiId": "default_thumbs_up" }));
        assert_eq!(body("file_0a1b-2c@3"), serde_json::json!({ "emojiId": "file_0a1b-2c", "emojiVersion": 3 }));
        assert_eq!(body("inv_9f8e-7d"), serde_json::json!({ "inventoryItemId": "inv_9f8e-7d" }));
        assert_eq!(boop_body(None).unwrap(), "{}");
        let (mut c, seen) = client(&[(200, "[]"), (200, r#"{"data":[{"id":"inv_1"}],"totalCount":1}"#)]);
        assert_eq!(c.own_files("emoji").unwrap(), Vec::<Value>::new());
        assert_eq!(c.inventory_emojis().unwrap().len(), 1);
        let seen = seen.lock().unwrap();
        assert!(seen[0].1.ends_with("/files?tag=emoji&n=100") && seen[1].1.ends_with("/inventory?types=emoji&n=100"), "{seen:?}");
    }

    #[test]
    fn a_redirect_is_no_proof_that_a_boop_or_a_request_was_sent() {
        let (mut c, _) = client(&[(302, "{}"), (301, "{}")]);
        assert_eq!(c.boop(A, None), Err(Error::OutcomeUnknown), "maybe sent: the cool-down stays");
        assert_eq!(c.request_invite(A), Err(Error::OutcomeUnknown));
    }

    #[test]
    fn nothing_odd_is_sent() {
        let (mut c, seen) = client(&[]);
        assert_eq!(c.boop(A, Some("file_123")), Err(Error::NotFound), "an uploaded emoji goes with its version");
        assert_eq!(c.boop(A, Some("file_123@0")), Err(Error::NotFound));
        assert_eq!(c.boop(A, Some("file_1/2@3")), Err(Error::NotFound));
        assert_eq!(c.boop(A, Some("inv_../x")), Err(Error::NotFound));
        assert_eq!(c.boop(A, Some("emoji_1")), Err(Error::NotFound));
        assert_eq!(c.boop("usr_bad/../x", None), Err(Error::NotFound));
        assert_eq!(c.request_invite("grp_x"), Err(Error::NotFound));
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn errors_come_back_as_the_clients() {
        let (mut c, _) = client(&[(429, "{}"), (400, r#"{"error":{"message":"You are not friends","status_code":400}}"#)]);
        assert!(matches!(c.boop(A, None), Err(Error::RateLimited(_))));
        c.limiter.lock().unwrap().blocked = None;
        assert!(matches!(c.request_invite(A), Err(Error::Refused(400, _))));
        let (mut c, _) = client(&[(200, r#"{"ok":false}"#)]);
        assert_eq!(c.pipeline_token().map(|_| ()), Err(Error::Unauthorized));
    }
}
