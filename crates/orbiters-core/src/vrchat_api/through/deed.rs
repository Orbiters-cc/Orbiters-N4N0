//! Everything a person may do in VRChat through another of their computers ([`Deed`]): a closed list, each with typed fields.
//!
//! The signed-in computer makes the request itself ([`Deed::made`]): the method and the path are written here, each id has to be
//! one of its kind, each text no longer than VRChat takes, and the account is the one signed in there. No path, no body and no
//! name of a field is ever taken from what was asked. The asking computer names what its client was about to send
//! ([`Deed::of`]), and only when that makes the very same request again: what has no name here does not go.
//!
//! To add one: a variant, its request in [`Deed::made`], its reading in [`Deed::of`]. Never here: sign-in, tokens, e-mail,
//! password, the second step, an account's end, purchases, uploads.

use super::wall::Served;
use crate::groups::{self as g, ArtSlot, PostDraft, RoleChange, RoleDraft, Visibility};
use crate::vrchat_accounts::is_user_id;
use crate::vrchat_api::favorites::{is_favorite_id, is_tag};
use crate::vrchat_api::social::{boop_body, invite_body, note_body, own_status_body, MessageKind, SLOTS};
use crate::vrchat_api::{encode, groups, instance_body, path_segment, CreateAccess, InstanceRegion};
use crate::vrchat_launch::is_destination;
use crate::vrchat_log::is_world_id;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Deed {
    // The account's own profile.
    Status { status: Option<String>, text: Option<String> },
    HomeWorld { world: String },
    Bio { text: String },
    /// An own picture's address, or none: the avatar's.
    Icon { url: String },
    /// `RRGGBB`.
    BannerColour { colour: String },
    BannerAvatar,
    BannerPicture { url: String },
    // Avatars and favourites.
    Wear { avatar: String },
    FavouriteWorld { world: String, group: String },
    FavouriteAvatar { avatar: String, group: String },
    Unfavourite { id: String },
    // Instances and invites.
    NewInstance { world: String, access: CreateAccess, region: InstanceRegion },
    /// `words`, of this and the next two: what is said with it. The signed-in computer finds the saved message for them itself
    /// ([`crate::vrchat_api::Client::invite_saying`]): one named by its place could say something else by then.
    Invite { user: String, location: String, words: Option<String> },
    InviteSelf { world: String, instance: String },
    RequestInvite { user: String, words: Option<String> },
    /// `request`: it is a request for an invite that is answered.
    AnswerInvite { notification: String, request: bool, words: String },
    /// `emoji` as [`boop_body`] takes it.
    Boop { user: String, emoji: Option<String> },
    HideNotification { id: String },
    /// The account's own note about someone.
    Note { user: String, text: String },
    // Groups: what this app offers there, as the account's role allows.
    JoinGroup { group: String },
    LeaveGroup { group: String },
    GroupPicture { group: String, slot: ArtSlot, file: String },
    MemberRole { group: String, user: String, role: String, add: bool },
    NewRole { group: String, role: RoleDraft },
    ChangeRole { group: String, role: String, change: RoleChange },
    DeleteRole { group: String, role: String },
    NewPost { group: String, title: String, text: String, visibility: Visibility, roles: Vec<String>, notify: bool },
    DeletePost { group: String, post: String },
}

/// The request of a [`Deed`], made here from its checked fields (the last of them, for one with words).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub(super) method: &'static str,
    /// Under `/api/1`.
    pub(super) path: String,
    pub(super) body: Option<String>,
    /// Whose turn it takes.
    pub(super) family: &'static str,
}

/// A text of `most` characters at most.
fn fits(text: &str, most: usize) -> bool {
    text.chars().count() <= most
}

/// A notification's id: VRChat's have several beginnings, all of them plain.
fn is_notification(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The address of a file VRChat keeps, as it is written in a profile.
fn is_own_picture(url: &str) -> bool {
    url.starts_with("https://api.vrchat.cloud/api/1/file/") && Served::of(url).is_some()
}

/// A right of a role by its name; the one that is all of them is given on vrchat.com alone.
fn is_right(right: &str) -> bool {
    !right.is_empty() && right.len() <= 64 && right.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Deed {
    /// Whether a picture may go with it.
    pub fn takes_photo(&self) -> bool {
        matches!(self, Deed::Invite { .. } | Deed::RequestInvite { .. })
    }

    /// What it says, and among which of the account's saved messages that goes.
    pub(super) fn words(&self) -> Option<(MessageKind, &str)> {
        match self {
            Deed::Invite { words, .. } => words.as_deref().map(|w| (MessageKind::Invite, w)),
            Deed::RequestInvite { words, .. } => words.as_deref().map(|w| (MessageKind::Request, w)),
            Deed::AnswerInvite { request, words, .. } => Some((if *request { MessageKind::RequestAnswer } else { MessageKind::Answer }, words)),
            _ => None,
        }
    }

    /// Whether every field is what it is there for.
    pub(super) fn is_right(&self, me: &str, photo: bool) -> bool {
        self.made(me, photo, self.words().map(|_| 0)).is_some()
    }

    /// Its request, for the account `me` signed in here; none when a field is not what it is there for. `slot`: the saved message
    /// its words are in, when it has some.
    pub(super) fn made(&self, me: &str, photo: bool, slot: Option<u8>) -> Option<Made> {
        if me.is_empty() || photo && !self.takes_photo() {
            return None;
        }
        let words = self.words();
        if words.is_some() != slot.is_some() || words.is_some_and(|(_, text)| text.trim().is_empty() || !fits(text, crate::social::MESSAGE_MAX)) {
            return None;
        }
        let with = |family, method, path: String, body: Option<String>| Some(Made { method, path, body, family });
        let empty = || Some("{}".to_string());
        let own = format!("/users/{}", encode(me));
        let profile = |body: Value| with("users", "PUT", format!("/profile/{}", encode(me)), Some(body.to_string()));
        let favourite = |kind: &str, id: &str, group: &str| with("favorites", "POST", "/favorites".into(), Some(json!({ "type": kind, "favoriteId": id, "tags": [group] }).to_string()));
        let in_group = |group: &str, method, rest: String, body| g::is_group_id(group).then(|| Made { method, path: format!("/groups/{}{rest}", encode(group)), body, family: groups::WRITES });
        let place = |path: String| if photo { format!("{path}/photo") } else { path };
        match self {
            Deed::Status { status, text } => with("users", "PUT", own, Some(own_status_body(status.as_deref(), text.as_deref()).ok()?)),
            Deed::HomeWorld { world } if is_world_id(world) => with("users", "PUT", own, Some(json!({ "homeLocation": world }).to_string())),
            Deed::Bio { text } if fits(text, crate::launcher::BIO_MAX) => profile(json!({ "bio": text })),
            Deed::Icon { url } if url.is_empty() || is_own_picture(url) => profile(json!({ "userIcon": url })),
            Deed::BannerColour { colour } if colour.len() == 6 && colour.bytes().all(|b| b.is_ascii_hexdigit()) => profile(json!({ "bannerType": "color", "bannerColor": colour })),
            Deed::BannerAvatar => profile(json!({ "bannerType": "avatarBanner" })),
            Deed::BannerPicture { url } if is_own_picture(url) => profile(json!({ "bannerType": "customImage", "bannerCustomUrl": url })),
            Deed::Wear { avatar } if crate::contracts::avatar_gun::is_avatar_id(avatar) => with("avatars", "PUT", format!("/avatars/{}/select", encode(avatar)), None),
            Deed::FavouriteWorld { world, group } if is_world_id(world) && is_tag(group) => favourite("world", world, group),
            Deed::FavouriteAvatar { avatar, group } if crate::contracts::avatar_gun::is_avatar_id(avatar) && is_tag(group) => favourite("avatar", avatar, group),
            Deed::Unfavourite { id } if is_favorite_id(id) => with("favorites", "DELETE", format!("/favorites/{}", encode(id)), None),
            Deed::NewInstance { world, access, region } if is_world_id(world) => with("instances", "POST", "/instances".into(), Some(instance_body(world, me, *access, *region).to_string())),
            Deed::Invite { user, location, .. } if is_user_id(user) => with("invites", "POST", place(format!("/invite/{}", encode(user))), Some(invite_body(location, slot).ok()?)),
            Deed::InviteSelf { world, instance } if is_destination(world, instance) => with("invites", "POST", format!("/invite/myself/to/{}:{}", path_segment(world), path_segment(instance)), empty()),
            Deed::RequestInvite { user, .. } if is_user_id(user) && slot.is_none_or(|s| s < SLOTS) => {
                let body = slot.map_or_else(|| "{}".into(), |slot| json!({ "requestSlot": slot }).to_string());
                with("invites", "POST", place(format!("/requestInvite/{}", encode(user))), Some(body))
            }
            Deed::AnswerInvite { notification, .. } if is_notification(notification) && slot.is_some_and(|s| s < SLOTS) => with("invites", "POST", format!("/invite/{}/response", encode(notification)), Some(json!({ "responseSlot": slot }).to_string())),
            Deed::Boop { user, emoji } if is_user_id(user) => with("invites", "POST", format!("/users/{}/boop", encode(user)), Some(boop_body(emoji.as_deref()).ok()?)),
            Deed::Note { user, text } if is_user_id(user) && fits(text, crate::launcher::NOTE_MAX) => with("users", "POST", "/userNotes".into(), Some(note_body(user, text))),
            Deed::HideNotification { id } if is_notification(id) => with("notifications", "PUT", format!("/auth/user/notifications/{}/hide", encode(id)), None),
            Deed::JoinGroup { group } => in_group(group, "POST", "/join".into(), empty()),
            Deed::LeaveGroup { group } => in_group(group, "POST", "/leave".into(), empty()),
            Deed::GroupPicture { group, slot, file } if g::is_file_id(file) => in_group(group, "PUT", String::new(), Some(groups::art_body(*slot, file))),
            Deed::MemberRole { group, user, role, add } if (is_user_id(user) || user == me) && g::is_role_id(role) => {
                in_group(group, if *add { "PUT" } else { "DELETE" }, format!("/members/{}/roles/{}", encode(user), encode(role)), None)
            }
            Deed::NewRole { group, role } if fits(&role.name, g::ROLE_NAME_MAX) && fits(&role.description, g::ROLE_DESCRIPTION_MAX) && role.permissions.len() <= 100 && role.permissions.iter().all(|r| is_right(r)) => {
                in_group(group, "POST", "/roles".into(), Some(groups::role_create_body(role)))
            }
            Deed::ChangeRole { group, role, change }
                if g::is_role_id(role) && !change.is_empty() && change.name.as_ref().is_none_or(|n| fits(n, g::ROLE_NAME_MAX)) && change.description.as_ref().is_none_or(|d| fits(d, g::ROLE_DESCRIPTION_MAX)) =>
            {
                in_group(group, "PUT", format!("/roles/{}", encode(role)), Some(groups::role_update_body(change)))
            }
            Deed::DeleteRole { group, role } if g::is_role_id(role) => in_group(group, "DELETE", format!("/roles/{}", encode(role)), None),
            Deed::NewPost { group, title, text, visibility, roles, notify } if fits(title, g::POST_TITLE_MAX) && fits(text, g::POST_TEXT_MAX) && roles.len() <= 100 && roles.iter().all(|r| g::is_role_id(r)) => {
                // The mark of a group photo is in the text already.
                let draft = PostDraft { title: title.clone(), text: text.clone(), visibility: *visibility, role_ids: roles.clone(), send_notification: *notify, group_photo: false, ..Default::default() };
                in_group(group, "POST", "/posts".into(), Some(groups::post_create_body(&draft)))
            }
            Deed::DeletePost { group, post } if g::is_post_id(post) => in_group(group, "DELETE", format!("/posts/{}", encode(post)), None),
            _ => None,
        }
    }

    /// What the client of the account `me` was about to send, by its name here, and whether a picture goes with it. Only what
    /// [`Deed::made`] makes again just the same.
    pub(super) fn of(method: &str, path: &str, body: Option<&str>, me: &str) -> Option<(Deed, bool)> {
        let body = match body {
            Some(body) => Some(serde_json::from_str::<Value>(body).ok()?),
            None => None,
        };
        let text = |name: &str| body.as_ref().and_then(|b| b[name].as_str()).map(str::to_string);
        let flag = |name: &str| body.as_ref().and_then(|b| b[name].as_bool());
        let list = |name: &str| body.as_ref().and_then(|b| b[name].as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
        let steps: Vec<&str> = path.strip_prefix('/')?.split('/').collect();
        let (steps, photo) = match steps.split_last() {
            Some((&"photo", rest)) => (rest, true),
            _ => (&steps[..], false),
        };
        let s = |s: &str| s.to_string();
        let deed = match (method, steps) {
            ("PUT", ["users", _]) => match text("homeLocation") {
                Some(world) => Deed::HomeWorld { world },
                None => Deed::Status { status: text("status"), text: text("statusDescription") },
            },
            ("PUT", ["profile", _]) => match (text("bio"), text("userIcon"), text("bannerType").as_deref()) {
                (Some(text), ..) => Deed::Bio { text },
                (_, Some(url), _) => Deed::Icon { url },
                (.., Some("color")) => Deed::BannerColour { colour: text("bannerColor")? },
                (.., Some("avatarBanner")) => Deed::BannerAvatar,
                (.., Some("customImage")) => Deed::BannerPicture { url: text("bannerCustomUrl")? },
                _ => return None,
            },
            ("PUT", ["avatars", avatar, "select"]) => Deed::Wear { avatar: s(avatar) },
            ("POST", ["favorites"]) => {
                let (id, group) = (text("favoriteId")?, list("tags").pop()?);
                match text("type")?.as_str() {
                    "world" => Deed::FavouriteWorld { world: id, group },
                    "avatar" => Deed::FavouriteAvatar { avatar: id, group },
                    _ => return None,
                }
            }
            ("DELETE", ["favorites", id]) => Deed::Unfavourite { id: s(id) },
            ("POST", ["instances"]) => {
                let access = match (text("type")?.as_str(), flag("canRequestInvite")) {
                    ("public", _) => CreateAccess::Public,
                    ("hidden", _) => CreateAccess::FriendsPlus,
                    ("friends", _) => CreateAccess::Friends,
                    ("private", Some(true)) => CreateAccess::InvitePlus,
                    ("private", _) => CreateAccess::Invite,
                    _ => return None,
                };
                Deed::NewInstance { world: text("worldId")?, access, region: serde_json::from_value(json!(text("region")?)).ok()? }
            }
            ("POST", ["invite", "myself", "to", place]) => {
                let (world, instance) = place.split_once(':')?;
                Deed::InviteSelf { world: s(world), instance: s(instance) }
            }
            // One that names a saved message by its place has no name here: its words go ([`Deed::Invite`]).
            ("POST", ["invite", user]) => Deed::Invite { user: s(user), location: text("instanceId")?, words: None },
            ("POST", ["requestInvite", user]) => Deed::RequestInvite { user: s(user), words: None },
            ("POST", ["users", user, "boop"]) => {
                let version = body.as_ref().and_then(|b| b["emojiVersion"].as_u64());
                let emoji = text("inventoryItemId").or_else(|| text("emojiId").map(|e| version.map_or(e.clone(), |v| format!("{e}@{v}")))); // i18n: not shown (an emoji's id)
                Deed::Boop { user: s(user), emoji }
            }
            ("POST", ["userNotes"]) => Deed::Note { user: text("targetUserId")?, text: text("note")? },
            ("PUT", ["auth", "user", "notifications", id, "hide"]) => Deed::HideNotification { id: s(id) },
            ("POST", ["groups", group, "join"]) => Deed::JoinGroup { group: s(group) },
            ("POST", ["groups", group, "leave"]) => Deed::LeaveGroup { group: s(group) },
            ("PUT", ["groups", group]) => match (text("bannerId"), text("iconId")) {
                (Some(file), None) => Deed::GroupPicture { group: s(group), slot: ArtSlot::Banner, file },
                (None, Some(file)) => Deed::GroupPicture { group: s(group), slot: ArtSlot::Icon, file },
                _ => return None,
            },
            ("PUT" | "DELETE", ["groups", group, "members", user, "roles", role]) => Deed::MemberRole { group: s(group), user: s(user), role: s(role), add: method == "PUT" },
            ("POST", ["groups", group, "roles"]) => {
                let role = RoleDraft {
                    name: text("name")?,
                    description: text("description")?,
                    permissions: list("permissions"),
                    self_assignable: flag("isSelfAssignable")?,
                    added_on_join: flag("isAddedOnJoin")?,
                    requires_two_factor: flag("requiresTwoFactor")?,
                };
                Deed::NewRole { group: s(group), role }
            }
            ("PUT", ["groups", group, "roles", role]) => {
                let change = RoleChange { name: text("name"), description: text("description"), self_assignable: flag("isSelfAssignable"), added_on_join: flag("isAddedOnJoin"), requires_two_factor: flag("requiresTwoFactor") };
                Deed::ChangeRole { group: s(group), role: s(role), change }
            }
            ("DELETE", ["groups", group, "roles", role]) => Deed::DeleteRole { group: s(group), role: s(role) },
            ("POST", ["groups", group, "posts"]) => {
                let visibility = [Visibility::Group, Visibility::Public].into_iter().find(|v| Some(v.wire()) == text("visibility").as_deref())?;
                Deed::NewPost { group: s(group), title: text("title")?, text: text("text")?, visibility, roles: list("roleIds"), notify: flag("sendNotification")? }
            }
            ("DELETE", ["groups", group, "posts", post]) => Deed::DeletePost { group: s(group), post: s(post) },
            _ => return None,
        };
        let made = deed.made(me, photo, None)?;
        let again = match &made.body {
            Some(body) => Some(serde_json::from_str::<Value>(body).ok()?),
            None => None,
        };
        (made.method == method && made.path == path && again == body).then_some((deed, photo))
    }

    /// The same deed in every word, its picture included: an id is good for one alone.
    pub(super) fn digest(&self, me: &str, photo: Option<&str>) -> String {
        use sha2::{Digest, Sha256};
        let whole = json!([me, self, photo]).to_string();
        Sha256::digest(whole.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "usr_00000000-0000-4000-8000-000000000001";
    const YOU: &str = "usr_00000000-0000-4000-8000-000000000002";
    const WORLD: &str = "wrld_00000000-0000-4000-8000-000000000003";

    /// Whatever a computer writes into a field, the request stays the one the deed is there for.
    #[test]
    fn no_field_leads_anywhere_else() {
        let s = |s: &str| s.to_string();
        for bad in ["../../auth", "usr_a/../../logout", "a%2Fb", "a?b=c", "", "a b", "wrld_a:1", "grp_a/members"] {
            let deeds = [
                Deed::HomeWorld { world: s(bad) },
                Deed::Wear { avatar: s(bad) },
                Deed::FavouriteWorld { world: s(WORLD), group: s(bad) },
                Deed::Unfavourite { id: s(bad) },
                Deed::NewInstance { world: s(bad), access: CreateAccess::Public, region: InstanceRegion::Eu },
                Deed::Invite { user: s(bad), location: format!("{WORLD}:1"), words: None },
                Deed::Invite { user: s(YOU), location: s(bad), words: None },
                Deed::InviteSelf { world: s(WORLD), instance: s(bad) },
                Deed::RequestInvite { user: s(bad), words: None },
                Deed::AnswerInvite { notification: s(bad), request: false, words: s("later") },
                Deed::Boop { user: s(bad), emoji: None },
                Deed::HideNotification { id: s(bad) },
                Deed::Note { user: s(bad), text: s("hi") },
                Deed::Note { user: s(YOU), text: "x".repeat(crate::launcher::NOTE_MAX + 1) },
                Deed::JoinGroup { group: s(bad) },
                Deed::MemberRole { group: s("grp_a"), user: s(bad), role: s("grol_a"), add: true },
                Deed::DeleteRole { group: s("grp_a"), role: s(bad) },
                Deed::DeletePost { group: s("grp_a"), post: s(bad) },
                Deed::BannerPicture { url: format!("https://api.vrchat.cloud/api/1/file/{bad}") },
            ];
            for deed in deeds {
                assert!(!deed.is_right(ME, false), "{deed:?}");
            }
        }
        let every = RoleDraft { name: s("a"), permissions: vec![s("*")], ..Default::default() };
        assert_eq!(Deed::NewRole { group: s("grp_a"), role: every }.made(ME, false, None), None, "every right at once");
        assert_eq!(Deed::JoinGroup { group: s("grp_a") }.made(ME, true, None), None, "a picture where none goes");
        // The account is the one signed in here, whoever asks.
        assert_eq!(Deed::Bio { text: s("hi") }.made(ME, false, None).unwrap().path, format!("/profile/{ME}"));
        assert!(serde_json::from_value::<Deed>(json!({ "bio": { "text": "hi", "user": YOU } })).is_err(), "no field of its own");
    }

    /// What has no name here does not go, nor a word more than its deed has.
    #[test]
    fn only_what_makes_the_same_request_again_is_named() {
        let named = |method: &str, path: &str, body: &str| Deed::of(method, path, (!body.is_empty()).then_some(body), ME).is_some();
        assert!(named("PUT", &format!("/users/{ME}"), r#"{"status":"active"}"#));
        for (method, path, body) in [
            ("PUT", format!("/users/{ME}"), r#"{"status":"active","email":"a@b"}"#),
            ("PUT", format!("/users/{ME}"), r#"{"password":"x"}"#),
            ("PUT", format!("/users/{YOU}"), r#"{"status":"active"}"#),
            ("PUT", "/logout".into(), ""),
            ("PUT", format!("/users/{ME}/delete"), ""),
            ("PUT", "/groups/grp_a".into(), r#"{"ownerId":"usr_b"}"#),
            ("DELETE", "/groups/grp_a".into(), ""),
            ("PUT", "/groups/grp_a/roles/grol_a".into(), r#"{"permissions":["*"]}"#),
            ("POST", "/file/image".into(), "{}"),
            ("POST", format!("/invite/{YOU}"), r#"{"instanceId":"wrld_a:1"}"#),
            ("POST", format!("/invite/{YOU}"), r#"{"instanceId":"wrld_00000000-0000-4000-8000-000000000003:1","messageSlot":3}"#),
        ] {
            assert!(!named(method, &path, body), "{method} {path} {body}");
        }
    }
}
