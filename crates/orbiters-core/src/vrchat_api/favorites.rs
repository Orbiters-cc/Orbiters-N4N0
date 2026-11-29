//! The account's world favourites (batch 1129, stream D: Previous instances' star): which worlds are in which of its world
//! favourite groups (`getFavorites` with `type=world`, every page), a world put in a group (`addFavorite`, `POST /favorites`
//! with `type`, `favoriteId` and one tag), and one taken out (`removeFavorite`, `DELETE /favorites/{favoriteId}`, the
//! `fvrt_…` id). Paths and bodies from the community OpenAPI spec (vrchatapi/specification). Every request goes through the
//! client's pacing (one a second per family) and its 429 back-off; a change is only ever the person's own press.
use super::*;

/// Pages read at most (four groups of a hundred without VRC+, more with it).
const PAGES: usize = 10;
/// What one world favourite group holds (`/auth/user/favoritelimits`' `maxFavoritesPerGroup.world` without VRC+).
pub const WORLD_GROUP_MOST: usize = 100;

/// A world in one of the account's world favourite groups.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldFavorite {
    /// VRChat's id of the favourite (`fvrt_…`): what taking it out names.
    pub id: String,
    pub world: String,
    /// The group's tag (`worlds1`…).
    pub group: String,
}

/// A favourite group's tag: a plain word, never a path.
pub(crate) fn is_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 64 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A favourite's id: `fvrt_` and a plain id, never a path.
fn is_favorite_id(id: &str) -> bool {
    id.strip_prefix("fvrt_").is_some_and(|rest| !rest.is_empty() && rest.len() <= 64 && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// One favourite as VRChat's `Favorite`: a world's, with a world id, its own id and a group tag (else nothing).
fn world_favorite(v: &serde_json::Value) -> Option<WorldFavorite> {
    if v.get("type").and_then(|t| t.as_str()) != Some("world") {
        return None;
    }
    let world = v.get("favoriteId").and_then(|t| t.as_str()).filter(|w| crate::vrchat_log::is_world_id(w))?;
    let id = v.get("id").and_then(|t| t.as_str()).filter(|id| is_favorite_id(id))?;
    let group = v.get("tags").and_then(|t| t.as_array()).and_then(|t| t.iter().filter_map(|t| t.as_str()).find(|t| is_tag(t)))?;
    Some(WorldFavorite { id: id.to_string(), world: world.to_string(), group: group.to_string() })
}

/// A page of `/favorites?type=world`: the worlds' favourites (a shape it does not read is left out, never the page), and how
/// many the page held.
fn parse_world_favorites(body: &[u8]) -> Result<(Vec<WorldFavorite>, usize)> {
    let list: Vec<serde_json::Value> = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
    Ok((list.iter().filter_map(world_favorite).collect(), list.len()))
}

impl Client {
    /// The account's world favourites, every page, in VRChat's order.
    pub fn world_favorites(asks: &mut impl Asks) -> Result<Vec<WorldFavorite>> {
        let mut all: Vec<WorldFavorite> = Vec::new();
        pages(asks, "favorites", PAGES, |page| format!("/favorites?type=world&n={PAGE}&offset={}", page * PAGE), |body| {
            let (found, held) = parse_world_favorites(body)?;
            for f in found {
                if !all.iter().any(|g| g.id == f.id) {
                    all.push(f);
                }
            }
            Ok(held)
        })?;
        Ok(all)
    }

    /// Puts `world` in the account's world favourite group `group`: the favourite VRChat made. The world lists kept of the
    /// favourites are let go (the Worlds sheet's Favorites shows it at once).
    pub fn add_world_favorite(&mut self, world: &str, group: &str) -> Result<WorldFavorite> {
        self.authenticated()?;
        if !crate::vrchat_log::is_world_id(world) || !is_tag(group) {
            return Err(Error::NotFound);
        }
        let body = serde_json::json!({ "type": "world", "favoriteId": world, "tags": [group] });
        let r = self.request("favorites", "POST", format!("{BASE}/favorites"), None, Some(body.to_string()));
        self.forget_favorite_lists();
        let v: serde_json::Value = serde_json::from_slice(&r?.body).map_err(|_| Error::InvalidResponse)?;
        world_favorite(&v).filter(|f| f.world == world).ok_or(Error::InvalidResponse)
    }

    /// Takes the favourite `id` (`fvrt_…`) out of its group.
    pub fn remove_favorite(&mut self, id: &str) -> Result<()> {
        self.authenticated()?;
        if !is_favorite_id(id) {
            return Err(Error::NotFound);
        }
        let r = self.request("favorites", "DELETE", format!("{BASE}/favorites/{}", encode(id)), None, None);
        self.forget_favorite_lists();
        r.map(drop)
    }

    /// The favourite world lists kept ([`Client::find_worlds`]) are not what VRChat holds any more.
    fn forget_favorite_lists(&mut self) {
        self.world_lists.retain(|path, _| !path.starts_with("/worlds/favorites"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Recorded {
        answers: Mutex<VecDeque<(u16, String)>>,
        seen: Arc<Mutex<Vec<String>>>,
    }
    impl Transport for Recorded {
        fn send(&self, r: Request) -> Result<Response> {
            self.seen.lock().unwrap().push(format!("{} {} {}", r.method, r.url, r.body.unwrap_or_default()));
            let (status, body) = self.answers.lock().unwrap().pop_front().expect("unexpected HTTP request");
            Ok(Response { status, body: body.into_bytes(), cookies: vec![], retry_after: Some("5".into()), location: None })
        }
    }
    fn client(answers: Vec<(u16, String)>) -> (Client, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(vec![]));
        let mut c = Client::new(Arc::new(Gate::for_duration(Duration::from_secs(3600))));
        c.transport = Arc::new(Recorded { answers: Mutex::new(answers.into()), seen: seen.clone() });
        c.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
        c.store = None;
        c.user = Some(User { id: "usr_test".into(), ..Default::default() });
        c.cookies.auth = "recorded".into();
        (c, seen)
    }
    fn world(n: usize) -> String {
        format!("wrld_00000000-0000-4000-8000-{n:012}")
    }
    fn favorite(n: usize, group: &str) -> serde_json::Value {
        serde_json::json!({"id": format!("fvrt_{n:08}"), "type": "world", "favoriteId": world(n), "tags": [group]})
    }

    #[test]
    fn the_world_favourites_are_read_page_after_page_and_only_worlds_kept() {
        let first: Vec<serde_json::Value> = (0..PAGE).map(|n| favorite(n, if n % 2 == 0 { "worlds1" } else { "worlds2" })).collect();
        let second = vec![
            favorite(PAGE, "worlds3"),
            serde_json::json!({"id": "fvrt_friend", "type": "friend", "favoriteId": "usr_x", "tags": ["group_0"]}),
            serde_json::json!({"id": "../x", "type": "world", "favoriteId": world(7), "tags": ["worlds1"]}),
            serde_json::json!({"id": "fvrt_notag", "type": "world", "favoriteId": world(8), "tags": ["bad tag"]}),
            favorite(0, "worlds1"),
        ];
        let (mut c, seen) = client(vec![(200, serde_json::Value::from(first).to_string()), (200, serde_json::Value::from(second).to_string())]);
        let all = Client::world_favorites(&mut c).unwrap();
        assert_eq!(all.len(), PAGE + 1, "a friend's, a misshapen one and a repeat left out");
        assert_eq!(all[PAGE], WorldFavorite { id: format!("fvrt_{PAGE:08}"), world: world(PAGE), group: "worlds3".into() });
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].starts_with("GET https://api.vrchat.cloud/api/1/favorites?type=world&n=100&offset=0"), "{}", seen[0]);
        assert!(seen[1].starts_with("GET https://api.vrchat.cloud/api/1/favorites?type=world&n=100&offset=100"), "{}", seen[1]);
    }

    #[test]
    fn a_world_is_put_in_a_group_and_taken_out_by_its_favourite() {
        let made = favorite(3, "worlds2").to_string();
        let (mut c, seen) = client(vec![(200, made), (200, r#"{"success":{"message":"ok","status_code":200}}"#.into())]);
        // A favourites list kept from before goes with a change; another list stays.
        c.world_lists.insert("/worlds/favorites?n=25&offset=0".into(), (Instant::now(), vec![], false));
        c.world_lists.insert("/worlds/active?n=25&offset=0".into(), (Instant::now(), vec![], false));
        let f = c.add_world_favorite(&world(3), "worlds2").unwrap();
        assert_eq!(f, WorldFavorite { id: "fvrt_00000003".into(), world: world(3), group: "worlds2".into() });
        assert_eq!(c.world_lists.keys().collect::<Vec<_>>(), ["/worlds/active?n=25&offset=0"]);
        c.remove_favorite(&f.id).unwrap();
        let seen = seen.lock().unwrap();
        let body: serde_json::Value = serde_json::from_str(seen[0].splitn(3, ' ').nth(2).unwrap()).unwrap();
        assert!(seen[0].starts_with("POST https://api.vrchat.cloud/api/1/favorites "), "{}", seen[0]);
        assert_eq!(body, serde_json::json!({"type": "world", "favoriteId": world(3), "tags": ["worlds2"]}));
        assert!(seen[1].starts_with("DELETE https://api.vrchat.cloud/api/1/favorites/fvrt_00000003"), "{}", seen[1]);
    }

    #[test]
    fn what_is_not_a_world_a_group_or_a_favourite_is_never_sent() {
        let (mut c, seen) = client(vec![]);
        assert_eq!(c.add_world_favorite("usr_x", "worlds1"), Err(Error::NotFound));
        assert_eq!(c.add_world_favorite(&world(1), "../worlds1"), Err(Error::NotFound));
        assert_eq!(c.remove_favorite("wrld_x"), Err(Error::NotFound));
        assert_eq!(c.remove_favorite("fvrt_../x"), Err(Error::NotFound));
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn vrchat_s_refusal_is_said_with_its_words() {
        let (mut c, _) = client(vec![(400, r#"{"error":{"message":"You already have that favorited","status_code":400}}"#.into())]);
        assert!(matches!(c.add_world_favorite(&world(1), "worlds1"), Err(Error::Refused(400, m)) if m.contains("already")));
        let (mut c, _) = client(vec![(429, "{}".into())]);
        assert_eq!(c.add_world_favorite(&world(1), "worlds1"), Err(Error::RateLimited(Duration::from_secs(5))));
        assert!(matches!(Client::world_favorites(&mut c), Err(Error::RateLimited(_))), "the back-off holds the reads too, with nothing asked");
    }

    #[test]
    fn signed_out_nothing_is_asked() {
        let (mut c, seen) = client(vec![]);
        c.user = None;
        assert!(Client::world_favorites(&mut c).is_err() && c.add_world_favorite(&world(1), "worlds1").is_err() && c.remove_favorite("fvrt_1").is_err());
        assert!(seen.lock().unwrap().is_empty());
    }
}
