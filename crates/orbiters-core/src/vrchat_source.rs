//! The single routing boundary for VRChat data. Call on background threads.
//! A direct session's cookies are private to `vrchat_api`; the fallback sees only the Orbiters bearer credential.
use crate::account::Api;
use orbiters_i18n::tr;
use crate::vrchat_api::{Avatar, Client, ClientLock, Error, Replaced, Step, Turns, User};
use std::sync::Arc;

/// Default bounded deadline for background [`Source::direct`] calls so no stalled request can linger unbounded.
const DIRECT_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Clone)]
pub struct Source {
    direct: Option<Arc<ClientLock>>,
    orbiters: Option<(Api, String)>,
    log_account: Option<String>,
    operation: Option<crate::vrchat_api::Operation>,
    /// Only while this VRChat account is the one signed in ([`Self::for_account`]).
    account: Option<String>,
}
impl Source {
    /// Personal-only operations preserve 401/expiry and rate-limit errors; never fall back to Orbiters.
    pub fn personal<T>(&self, user: &str, current: impl Fn() -> bool, f: impl FnOnce(&mut Client) -> crate::vrchat_api::Result<T>) -> crate::vrchat_api::Result<T> {
        self.personal_until(user, current, std::time::Instant::now() + std::time::Duration::from_secs(60), f)
    }
    pub fn personal_until<T>(&self, user: &str, current: impl Fn() -> bool, deadline: std::time::Instant, f: impl FnOnce(&mut Client) -> crate::vrchat_api::Result<T>) -> crate::vrchat_api::Result<T> {
        // Capture cancellation before contending for the mutex.
        let direct = self.direct.as_ref().ok_or(Error::Unauthorized)?;
        let operation = self.operation.as_ref().copied().ok_or(Error::Disabled)?.with_deadline(deadline);
        // Snapshot under the lock (bounded by `deadline`), then run pacing and HTTP I/O outside `ClientLock`.
        let result = direct.detached_until(
            deadline,
            "personal",
            |client| {
                if !client.signed_in() { return Err(Error::Unauthorized); }
                // Cached authenticated identity, no additional HTTP request.
                if client.signed_in_user_id() != Some(user) { return Err(Error::Unauthorized); }
                if !current() { return Err(Error::Disabled); }
                Ok(())
            },
            |client| client.with_operation(operation, f),
        )?;
        if !current() { return Err(Error::Disabled); }
        Ok(result)
    }
    /// Name of the active `ClientLock` holder when the client is currently locked, for timeout diagnostics.
    pub fn lock_holder(&self) -> Option<&'static str> {
        let holder = self.direct.as_ref()?.active_holder();
        (holder != "none").then_some(holder)
    }
    /// Which of [`Self::personal_until`]'s checks refuses a read of `user` now, without waiting for the client: the
    /// source's words for the log (never an id), "" when none does. Asked after a read refused within milliseconds, so
    /// that the report says why (production 12-13..12-14: "VRChat groups: the … read gave … after 0 ms").
    pub fn refusal(&self, user: &str, current: impl Fn() -> bool) -> &'static str {
        let Some(direct) = self.direct.as_ref() else { return "no VRChat session granted to this Orbiters account" }; // i18n: not shown (the log)
        let Some(operation) = self.operation else { return "no operation" }; // i18n: not shown (the log)
        let Some(client) = direct.try_locked() else { return "the client is busy" }; // i18n: not shown (the log)
        if let Some(why) = client.refused_now(operation) {
            return why;
        }
        if client.signed_in_user_id() != Some(user) {
            return "another VRChat account is signed in"; // i18n: not shown (the log)
        }
        if !current() {
            return "what the window asked for is no longer what shows"; // i18n: not shown (the log)
        }
        "nothing refuses it" // i18n: not shown (the log)
    }
    pub fn direct_available(&self) -> bool {
        self.direct.as_ref().is_some_and(|c| c.locked().signed_in())
    }
    /// Selection changes the playing account, so a matching log identity is mandatory.
    pub fn select_avatar(&self, id: &str) -> anyhow::Result<()> {
        self.select_avatar_while(id, || true)
    }
    /// [`Self::select_avatar`], sent only if `current` says so once there is nothing left to wait for.
    pub fn select_avatar_while(&self, id: &str, current: impl FnOnce() -> bool) -> anyhow::Result<()> {
        let playing = self.log_account.as_deref().ok_or(Error::Unauthorized)?;
        self.direct(|c| {
            if c.current_user()?.id != playing { return Err(Error::Unauthorized); }
            c.select_avatar_while(id, current)
        }).ok_or(Error::Unauthorized)?
    }
    pub fn new(direct: Option<Arc<ClientLock>>, orbiters: Option<(Api, String)>, log_account: Option<String>) -> Self {
        let operation = direct.as_ref().map(|c| c.locked().operation(std::time::Instant::now() + std::time::Duration::from_secs(60)));
        Self { direct, orbiters, log_account, operation, account: None }
    }
    pub fn scoped(direct: Option<Arc<ClientLock>>, orbiters: Option<(Api, String)>, log_account: Option<String>, operation: crate::vrchat_api::Operation) -> Self {
        Self { direct, orbiters, log_account, operation: Some(operation), account: None }
    }
    /// Read from and written to as `account` alone: with another one signed in by the time a request is made, there is no
    /// session. (A favourite, a personal list: what is read of one account is never changed in another.)
    pub fn for_account(self, account: &str) -> Self {
        Self { account: Some(account.into()), ..self }
    }
    /// [`Self::direct`] for a read of several requests: the client is held for one at a time ([`Turns`]).
    fn in_turns<T>(&self, f: impl FnOnce(&mut Turns) -> crate::vrchat_api::Result<T>) -> Option<anyhow::Result<T>> {
        let client = self.direct.as_ref()?;
        if !client.locked().signed_in() {
            return None;
        }
        let mut turns = Turns::new(client);
        if self.account.as_deref().is_some_and(|account| !turns.are_of(account)) {
            return None;
        }
        match f(&mut turns) {
            // Another account signed in meanwhile: what this one's session would have said is not what is known without one.
            Err(Error::Disabled | Error::Unauthorized) if !turns.overtaken() => None,
            r => Some(r.map_err(Into::into)),
        }
    }
    fn direct<T>(&self, f: impl FnOnce(&mut Client) -> crate::vrchat_api::Result<T>) -> Option<anyhow::Result<T>> {
        let direct = self.direct.as_ref()?;
        let deadline = std::time::Instant::now() + DIRECT_WAIT;
        let op = self.operation.map(|o| o.with_deadline(deadline));
        let ran = direct.detached_until(
            deadline,
            "direct",
            |c| if c.signed_in() && self.account.as_deref().is_none_or(|account| c.signed_in_user_id() == Some(account)) { Ok(()) } else { Err(Error::Unauthorized) },
            |c| {
                let op = op.unwrap_or_else(|| c.operation(deadline));
                c.with_operation(op, f)
            },
        );
        match ran {
            Err(Error::Disabled | Error::Unauthorized) => None,
            r => Some(r.map_err(Into::into)),
        }
    }
    /// [`Self::direct`] of what Orbiters can answer too: none also when VRChat is used through another computer that cannot
    /// be asked now, so that a computer with no sign-in of its own has at least what it had without that one.
    fn direct_or_public<T>(&self, f: impl FnOnce(&mut Client) -> crate::vrchat_api::Result<T>) -> Option<anyhow::Result<T>> {
        let said = self.direct(f)?;
        let away = said.as_ref().is_err_and(|e| matches!(e.downcast_ref::<Error>(), Some(Error::Unavailable | Error::DeadlineExceeded | Error::NotThrough | Error::OlderThere)));
        if away && self.direct.as_ref().is_some_and(|c| c.locked().goes_through()) { None } else { Some(said) }
    }
    pub fn avatar(&self, id: &str) -> anyhow::Result<Option<Avatar>> {
        if let Some(r) = self.direct_or_public(|c| c.avatar(id)) {
            return match r {
                Err(e) if e.downcast_ref::<Error>() == Some(&Error::NotFound) => Ok(None),
                r => r.map(Some),
            };
        }
        let Some((api, token)) = &self.orbiters else { return Ok(None) };
        let response = api
            .agent()
            .get(&api.url(&format!("vrchat/avatars/thumbnails?ids={}", crate::vrchat_api::encode(id))))
            .header("Authorization", &format!("Bearer {token}"))
            .call()?;
        let v: serde_json::Value = Api::json(response)?;
        let Some(a) = v.get("avatars").and_then(|v| v.get(id)).filter(|v| !v.is_null()) else { return Ok(None) };
        Ok(Some(Avatar {
            id: id.into(),
            name: a["name"].as_str().unwrap_or_default().into(),
            thumbnail_image_url: a["thumbnailUrl"].as_str().unwrap_or_default().into(),
            image_url: a["imageUrl"].as_str().unwrap_or_default().into(),
            ..Default::default()
        }))
    }
    /// The avatars and worlds among `ids` the signed-in VRChat account uploaded (VRChat's answers kept a day). None
    /// without a personal session: Orbiters' fallback cannot tell.
    pub fn owned(&self, ids: &[String]) -> anyhow::Result<Vec<String>> {
        let mut owned = Vec::new();
        for id in ids {
            match self.direct(|c| c.owns(id)) {
                None => return Ok(Vec::new()),
                Some(Ok(true)) => owned.push(id.clone()),
                Some(Ok(false)) => {}
                Some(Err(e)) => return Err(e),
            }
        }
        Ok(owned)
    }
    /// The author's VRChat user ID of `id` if already in the client's day-long cache; makes no request.
    pub fn cached_author(&self, id: &str) -> Option<String> {
        self.direct(|c| Ok(c.cached_author_of(id)))?.ok().flatten()
    }
    /// The author VRChat user IDs for `ids` (avatars or worlds), using the personal session's day-long cache.
    pub fn authors(&self, ids: &[String]) -> anyhow::Result<std::collections::HashMap<String, String>> {
        let mut out = std::collections::HashMap::new();
        for id in ids {
            match self.direct(|c| c.author_of(id)) {
                None => return Ok(std::collections::HashMap::new()),
                Some(Ok(Some(author))) => {
                    out.insert(id.clone(), author);
                }
                Some(Ok(None)) => {}
                Some(Err(e)) => return Err(e),
            }
        }
        Ok(out)
    }
    /// Replaces the picture of an avatar or world the signed-in VRChat account uploaded
    /// ([`crate::vrchat_api::replace_image`]). A change has no fallback: it needs the personal session.
    pub fn replace_image(&self, id: &str, png: &[u8], progress: impl FnMut(Step)) -> anyhow::Result<Replaced> {
        let Some(client) = self.direct.as_ref().filter(|c| c.locked().signed_in()) else {
            anyhow::bail!("{}", tr("Sign in to VRChat in Settings to change pictures."))
        };
        Ok(crate::vrchat_api::replace_image(client, id, png, progress)?)
    }
    /// A world's thumbnail address: VRChat's own answer when signed in (private worlds too), else Orbiters' Map explorer
    /// (public worlds only). `None` when neither knows it.
    pub fn world_thumbnail(&self, id: &str) -> anyhow::Result<Option<String>> {
        if let Some(r) = self.direct_or_public(|c| c.world_thumbnail(id)) {
            match r {
                Ok(url) if !url.is_empty() => return Ok(Some(url)),
                Err(e) if e.downcast_ref::<Error>() != Some(&Error::NotFound) => return Err(e),
                _ => {}
            }
        }
        let api = match &self.orbiters {
            Some((api, _)) => api.clone(),
            None => Api::new(crate::account::Server::current()),
        };
        let Some(page) = api.world(id)? else { return Ok(None) };
        Ok(page.world.thumbnail_url.or(page.world.image_url).filter(|u| !u.is_empty()))
    }
    /// Where the picture of `user` is, a friend or not, as VRChat's client shows it ([`User::picture`]). `None` without a personal session
    /// (Orbiters' servers are never asked about people) or when VRChat names none.
    pub fn person_picture(&self, user: &str) -> anyhow::Result<Option<String>> {
        let Some(answer) = self.direct(|c| c.user(user)) else { return Ok(None) };
        Ok(Some(answer?.picture().to_string()).filter(|u| u.starts_with("https://")))
    }
    /// A page of a world list: VRChat's own answer through the personal session when signed in, else Orbiters' public
    /// Map explorer (a search, the featured worlds; the lists only VRChat has say to sign in).
    pub fn worlds(&self, list: &crate::maps::WorldList, page: usize) -> anyhow::Result<crate::maps::FoundWorlds> {
        use crate::maps::{FoundBy, FoundWorlds};
        let mut found = match self.direct_or_public(|c| c.find_worlds(list, page)) {
            Some(r) => r.map(|(items, more)| FoundWorlds { items, more, source: FoundBy::Vrchat })?,
            None => {
                let api = match &self.orbiters {
                    Some((api, _)) => api.clone(),
                    None => Api::new(crate::account::Server::current()),
                };
                api.find_worlds(list, page)?
            }
        };
        // What VRC Search adds, by world id, through Orbiters for a member signed in there (never in place of VRChat's).
        if let Some((api, token)) = &self.orbiters {
            crate::vrc_search::enrich(api, token, &mut found.items);
        }
        Ok(found)
    }

    /// VRC Search's VibeDive through Orbiters: worlds like these, or of these themes. Needs Orbiters' sign-in.
    pub fn worlds_like(&self, like: &crate::vrc_search::Like) -> anyhow::Result<crate::maps::FoundWorlds> {
        let Some((api, token)) = &self.orbiters else { anyhow::bail!("{}", tr("Sign in to Orbiters to find worlds like this one.")) };
        let items = api.vrc_search_like(token, like)?.into_iter().map(|f| crate::maps::FoundWorld { world: f.world, vrc_search: Some(f.data), ..Default::default() }).collect();
        Ok(crate::maps::FoundWorlds { items, more: false, source: crate::maps::FoundBy::VrcSearch })
    }
    /// The signed-in VRChat account's world playlists (favourite groups): tag and name. Needs the personal session.
    pub fn favorite_world_groups(&self) -> anyhow::Result<Vec<(String, String)>> {
        match self.direct(|c| c.favorite_world_groups()) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The signed-in VRChat account's world favourites (which world in which group), every page. Needs the personal session.
    pub fn world_favorites(&self) -> anyhow::Result<Vec<crate::vrchat_api::WorldFavorite>> {
        match self.in_turns(|c| Client::world_favorites(c)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// Puts `world` in the signed-in account's world favourite group `group` (the person's own press). Needs the personal session.
    pub fn add_world_favorite(&self, world: &str, group: &str) -> anyhow::Result<crate::vrchat_api::WorldFavorite> {
        match self.direct(|c| c.add_world_favorite(world, group)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// Takes the favourite `id` (`fvrt_…`) out of its group (the person's own press). Needs the personal session.
    pub fn remove_favorite(&self, id: &str) -> anyhow::Result<()> {
        match self.direct(|c| c.remove_favorite(id)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The avatar the signed-in account wears as VRChat has it now (the one its game starts in next). Needs the personal session.
    pub fn worn_avatar(&self) -> anyhow::Result<String> {
        match self.direct(|c| c.worn_avatar()) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// Chooses the avatar `id` for the signed-in account while its game is not running (the person's own press; VRChat's
    /// site's "Change Into Avatar"): the one VRChat says it wears after. Needs the personal session.
    pub fn choose_avatar(&self, id: &str) -> anyhow::Result<String> {
        match self.direct(|c| c.choose_avatar(id)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The signed-in account's avatar favourites (which avatar in which group), every page. Needs the personal session.
    pub fn avatar_favorites(&self) -> anyhow::Result<Vec<crate::vrchat_api::AvatarFavorite>> {
        match self.in_turns(|c| Client::avatar_favorites(c)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// How many avatar favourite groups the signed-in account may use, and what each holds. Needs the personal session.
    pub fn avatar_favorite_limits(&self) -> anyhow::Result<crate::vrchat_api::AvatarFavoriteLimits> {
        match self.direct(|c| c.avatar_favorite_limits()) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// Puts `avatar` in the signed-in account's avatar favourite group `group` (the person's own press). Needs the personal session.
    pub fn add_avatar_favorite(&self, avatar: &str, group: &str) -> anyhow::Result<crate::vrchat_api::AvatarFavorite> {
        match self.direct(|c| c.add_avatar_favorite(avatar, group)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The signed-in VRChat account's avatar favourite groups: tag and name, in VRChat's order. Needs the personal session.
    pub fn favorite_avatar_groups(&self) -> anyhow::Result<Vec<(String, String)>> {
        match self.direct(|c| c.favorite_avatar_groups()) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The public avatars of the account's avatar favourite group `tag`, every page. Needs the personal session.
    pub fn favorite_avatars(&self, tag: &str) -> anyhow::Result<Vec<Avatar>> {
        match self.in_turns(|c| Client::favorite_avatars(c, tag)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The avatar as the personal session sees it (its release status, builds, author); None when VRChat does not know it.
    /// Never Orbiters' fallback, which cannot say whether it is public. Needs the personal session.
    pub fn avatar_seen(&self, id: &str) -> anyhow::Result<Option<Avatar>> {
        match self.direct(|c| c.avatar(id)) {
            Some(Err(e)) if e.downcast_ref::<Error>() == Some(&Error::NotFound) => Ok(None),
            Some(r) => r.map(Some),
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The avatar as VRChat says it now, with each build's file (Public Avatars' details); None when VRChat does not know
    /// it. Needs the personal session.
    pub fn avatar_now(&self, id: &str) -> anyhow::Result<Option<Avatar>> {
        match self.direct(|c| c.avatar_now(id)) {
            Some(Err(e)) if e.downcast_ref::<Error>() == Some(&Error::NotFound) => Ok(None),
            Some(r) => r.map(Some),
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// The signed-in account's own public avatars, page `page`, and whether more may follow. Needs the personal session.
    pub fn own_avatars(&self, page: usize) -> anyhow::Result<(Vec<Avatar>, bool)> {
        match self.in_turns(|c| Client::own_avatars(c, page)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// What VRChat measured of an avatar file's version (sizes, counts). Needs the personal session.
    pub fn file_analysis(&self, file: &str, version: u64) -> anyhow::Result<Option<crate::vrchat_api::FileAnalysis>> {
        match self.direct(|c| c.file_analysis(file, version)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// VRChat's featured public avatars, page `page`, and whether more may follow. Needs the personal session.
    pub fn featured_avatars(&self, page: usize) -> anyhow::Result<(Vec<Avatar>, bool)> {
        match self.in_turns(|c| Client::featured_avatars(c, page)) {
            Some(r) => r,
            None => Err(Error::Unauthorized.into()),
        }
    }
    /// A new private instance of `world`, owned by `user`, who is signed in (another signed in meanwhile: refused). `handoff` is
    /// asked as the request goes, after its turn came. Needs the personal session.
    pub fn create_private_instance(&self, user: &str, handoff: crate::handoff::Handoff, world: &str, region: &str) -> crate::vrchat_api::Result<String> {
        self.personal(user, || true, |c| c.with_handoff(handoff, |c| c.create_private_instance(world, region)))
    }
    /// An invite to oneself to `world`'s instance `instance`, shown in VRChat. Needs the personal session.
    pub fn invite_self(&self, world: &str, instance: &str) -> anyhow::Result<()> {
        match self.direct(|c| c.invite_self(world, instance)) {
            Some(r) => r,
            None => anyhow::bail!("{}", tr("Sign in to VRChat in Orbiters - N4N0's Settings to be invited.")),
        }
    }
    pub fn friends(&self) -> anyhow::Result<Vec<User>> {
        let local = || {
            crate::vrchat_accounts::friends(self.log_account.as_deref())
                .into_iter()
                .map(|f| User { id: f.id, display_name: f.name, user_icon: f.image.unwrap_or_default(), ..Default::default() })
                .collect::<Vec<_>>()
        };
        if let Some(r) = self.in_turns(|c| Client::friends(c)) {
            return r.map(|direct| merge_friends(direct, local()));
        }
        Ok(local())
    }
    pub fn user(&self, id: &str) -> anyhow::Result<Option<User>> {
        self.direct(|c| c.user(id)).transpose()
    }
    /// None preserves the existing unverified link: missing/private access is not proof that an instance closed.
    pub fn instance_alive(&self, world: &str, instance: &str) -> anyhow::Result<Option<bool>> {
        self.direct(|c| c.instance_alive(world, instance)).unwrap_or(Ok(None))
    }
    /// [`Self::instance_alive`] as VRChat said it `at_most` ago, and how long ago that was.
    pub fn instance_seen(&self, world: &str, instance: &str, at_most: std::time::Duration) -> anyhow::Result<(Option<bool>, std::time::Duration)> {
        self.direct(|c| c.instance_seen(world, instance, at_most)).unwrap_or(Ok((None, std::time::Duration::ZERO)))
    }
    pub fn current_user(&self) -> anyhow::Result<Option<User>> {
        self.direct(Client::current_user).transpose()
    }
    /// The Windows build of the signed-in account's own avatar `id`, written into `to` (with progress as
    /// `progress(read, total)`, which stops it by answering false): which file it is. Only VRChat's own session is
    /// asked; the file itself is read without the session's cookie and without holding the client.
    pub fn own_avatar_build(&self, id: &str, to: &mut dyn std::io::Write, progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> anyhow::Result<crate::vrchat_api::OwnBuild> {
        let (build, download) = match self.direct(|c| c.own_avatar_build(id).map(|b| (b, c.build_download()))) {
            Some(r) => r?,
            None => return Err(Error::Unauthorized.into()),
        };
        download.write(&build, to, progress)?;
        Ok(build)
    }
    pub fn image(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        if let Some(r) = self.direct(|c| c.image(url)) {
            return r;
        }
        match &self.orbiters {
            Some((api, _)) => api.image(url),
            None => Api::new(crate::account::Server::current()).image(url),
        }
    }
}

/// The signed-in account's friends as VRChat listed them, a picture VRCX or VRCNext kept filling one VRChat left
/// empty. Nobody is added from them: what they hold may be another account's friends on this computer (another VRChat
/// account, one VRCX last used, a profile VRCNext only looked at), or people unfriended since.
fn merge_friends(direct: Vec<User>, local: Vec<User>) -> Vec<User> {
    let pictures: std::collections::HashMap<String, String> = local.into_iter().filter(|u| !u.user_icon.is_empty()).map(|u| (u.id, u.user_icon)).collect();
    let mut seen = std::collections::HashSet::new();
    let mut users: Vec<_> = direct.into_iter().filter(|u| u.id.starts_with("usr_") && seen.insert(u.id.clone())).collect();
    for u in &mut users {
        if u.user_icon.is_empty() {
            if let Some(picture) = pictures.get(&u.id) {
                u.user_icon = picture.clone();
            }
        }
    }
    users.sort_by_cached_key(|u| orbiters_i18n::sort_key(&u.display_name));
    users
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_friends_win_over_local_duplicates() {
        let user = |id: &str, name: &str| User { id: id.into(), display_name: name.into(), ..Default::default() };
        let pictured = User { user_icon: "https://api.vrchat.cloud/a".into(), ..user("usr_a", "Stale") };
        let merged = merge_friends(vec![user("usr_a", "Fresh")], vec![pictured, user("usr_b", "Other"), user("invalid", "Skip")]);
        // CORE2-6: with a VRChat sign-in the list is that account's friends; the local apps only fill a picture.
        assert_eq!(merged.iter().map(|u| u.display_name.as_str()).collect::<Vec<_>>(), ["Fresh"], "usr_b may be another account's friend");
        assert_eq!(merged[0].user_icon, "https://api.vrchat.cloud/a");
    }
    #[test]
    fn world_search_without_a_session_asks_orbiters_map_explorer() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut data = [0; 4096];
            let n = s.read(&mut data).unwrap();
            let request = String::from_utf8_lossy(&data[..n]).to_string();
            assert!(request.starts_with("GET /maps/search?q=black%20cat&page=1 "), "{request}");
            assert!(!request.to_ascii_lowercase().contains("cookie:"));
            let body = r#"{"items":[{"worldId":"wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd","name":"The Black Cat","authorName":"spooky",
                "thumbnailUrl":"https://api.vrchat.cloud/x/256","capacity":40,"tags":["chill"],"preview":{"id":3},"pictures":4,
                "performance":{"fps":71.6,"fps_low":40,"ratio":0.8}},{"name":"no id"}],"hasMore":true,"source":"vrchat"}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        // An expired personal session falls back too.
        let direct = crate::vrchat_api::tests::expired_session();
        let source = Source::new(Some(Arc::new(ClientLock::new(direct))), Some((api, "orbit-test".into())), None);
        let found = source.worlds(&crate::maps::WorldList::Search("black cat".into()), 1).unwrap();
        server.join().unwrap();
        assert_eq!(found.source, crate::maps::FoundBy::Orbiters);
        assert!(found.more);
        assert_eq!(found.items.len(), 1, "an item without its id is left out");
        let w = &found.items[0];
        assert!(w.preview);
        assert_eq!((w.pictures, w.world.capacity, w.world.performance.as_ref().map(|p| p.fps)), (4, Some(40), Some(72)));
        // The lists only VRChat has need its session; no request is sent.
        let offline = Source::new(None, Some((Api::at("http://127.0.0.1:9"), "t".into())), None);
        assert!(offline.worlds(&crate::maps::WorldList::Favorites, 0).unwrap_err().to_string().contains("Sign in to VRChat"));
        assert!(offline.invite_self("wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd", "1").is_err());
    }
    /// Through another computer that is away: what Orbiters gives a computer with no sign-in, not less.
    #[test]
    fn what_orbiters_knows_still_comes_while_the_other_computer_is_away() {
        use crate::vrchat_api::through::carry::{Carried, Carrier, Photo};
        use std::io::{Read, Write};
        struct Away;
        impl Carrier for Away {
            fn carry(&self, _: &[u8], _: std::time::Duration, _: &dyn Fn() -> bool) -> Carried {
                Carried::NotSent
            }
            fn who(&self) -> Option<String> {
                None
            }
            fn lend(&self, _: &[u8]) -> Option<Photo> {
                None
            }
            fn done_with(&self, _: &Photo) {}
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0; 4096]).unwrap();
            let body = r#"{"avatars":{"avtr_test":{"name":"Fox","thumbnailUrl":"https://api.vrchat.cloud/x"}}}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let gate = Arc::new(crate::vrchat_api::Gate::for_duration(std::time::Duration::from_secs(60)));
        let through = Client::through(gate, User { id: "usr_a".into(), ..Default::default() }, Arc::new(Away));
        let source = Source::new(Some(Arc::new(ClientLock::new(through))), Some((api, "t".into())), None);
        assert_eq!(source.avatar("avtr_test").unwrap().map(|a| a.name).as_deref(), Some("Fox"));
        server.join().unwrap();
    }
    #[test]
    fn orbiters_fallback_never_receives_vrchat_cookies() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut data = [0; 4096];
            let n = s.read(&mut data).unwrap();
            let request = String::from_utf8_lossy(&data[..n]).to_ascii_lowercase();
            assert!(request.contains("authorization: bearer orbit-test"));
            assert!(!request.contains("cookie:"));
            let body = r#"{"avatars":{}}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        // The direct request really starts with a cookie, expires, and then falls back to Orbiters.
        let direct = crate::vrchat_api::tests::expired_session();
        assert!(direct.signed_in());
        assert!(Source::new(Some(Arc::new(ClientLock::new(direct))), Some((api, "orbit-test".into())), None).avatar("avtr_test").unwrap().is_none());
        server.join().unwrap();
    }
}
