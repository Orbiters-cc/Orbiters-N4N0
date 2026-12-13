//! VRC Search (search.vrcwwt.com) through Orbiters (batch 1202 round 2): what it knows of worlds beyond VRChat's own fields
//! (themes from its analysis, the languages of a world's text, the favourites-to-visits signal, its page), its VibeDive
//! recommendations ("worlds like this one", by shared themes and by what the same players favourite) and its public group
//! events. Its terms allow 5 requests a minute for the whole app, every install counted: the app never asks it, Orbiters'
//! server does, once for everyone, cached (`/n4n0/vrc-search`, `batch-1202/WORLDS-SOURCES.md`).
//!
//! Everything here is other people's text: shown, never followed. VRChat's own fields are never replaced by these.

use crate::account::Api;
use crate::community::Refused;
use crate::groups as g;
use crate::maps::World;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// VRC Search's site, which every place showing its data links to ("Data from VRC Search").
pub const SITE: &str = "https://search.vrcwwt.com/";

/// What VRC Search adds to a world.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldData {
    pub world_id: String,
    /// Up to five themes from VRC Search's analysis of the world ("cozy", "rain"…).
    pub themes: Vec<String>,
    /// The languages of the world's own text, and its creator's (ISO 639-3).
    pub languages: Vec<String>,
    pub creator_languages: Vec<String>,
    /// windows, android, ios.
    pub platforms: Vec<String>,
    pub visits: Option<u64>,
    pub favorites: Option<u64>,
    /// Favourites to visits, VRC Search's ranking signal.
    pub vf_ratio: Option<f64>,
    /// The world's page on VRC Search (its terms ask to link there).
    pub url: String,
    /// Recommendations: the liked worlds whose players led to it, and the themes it shares with them.
    pub because: Vec<String>,
    pub shared_themes: Vec<String>,
}

/// A world VRC Search found or recommends: VRChat's fields as it repeats them, and what it adds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub world: World,
    pub data: WorldData,
}

/// What VRC Search knows of the worlds asked: those it has; `pending`, those Orbiters will ask it later (it was busy).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Worlds {
    pub items: Vec<WorldData>,
    pub pending: Vec<String>,
}

/// Why VRC Search's data could not be had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// Orbiters' server does not offer it (not turned on, or from before it).
    Off,
    /// Sign in to Orbiters.
    SignIn,
    /// Busy for everyone: try again in this many seconds.
    Busy(u64),
    /// VRC Search changed its terms: paused until Orbiters reads them.
    Paused,
    /// Not reached (the words).
    Unreachable(String),
}

impl Why {
    pub fn of(e: &anyhow::Error) -> Why {
        match Refused::of(e) {
            Some(r) if r.code.as_deref() == Some("disabled") || r.status == 404 => Why::Off,
            Some(r) if r.status == 401 || r.status == 403 => Why::SignIn,
            Some(r) if r.code.as_deref() == Some("paused") => Why::Paused,
            Some(r) if r.code.as_deref() == Some("busy") || r.status == 429 || r.status == 503 => Why::Busy(60),
            Some(r) => Why::Unreachable(g::label(&r.message, 160)),
            None => Why::Unreachable(g::label(&e.to_string(), 160)),
        }
    }
}

/// What VRC Search adds to these worlds, kept here six hours (a world it does not know, an hour): only those not kept are
/// asked, in one request; whatever fails leaves them as they are (VRC Search's data is an addition, never needed).
pub fn enrich(api: &Api, token: &str, items: &mut [crate::maps::FoundWorld]) {
    use crate::locks::*;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    static KEPT: std::sync::Mutex<Option<HashMap<String, (Instant, Option<WorldData>)>>> = std::sync::Mutex::new(None);
    let fresh = |at: &Instant, data: &Option<WorldData>| at.elapsed() < Duration::from_secs(if data.is_some() { 6 * 3600 } else { 3600 });
    let missing: Vec<String> = {
        let kept = KEPT.locked();
        items.iter().map(|f| f.world.world_id.clone()).filter(|id| is_world_id(id) && !kept.as_ref().and_then(|k| k.get(id)).is_some_and(|(at, d)| fresh(at, d))).collect()
    };
    if !missing.is_empty() {
        if let Ok(answer) = api.vrc_search_worlds(token, &missing) {
            let mut kept = KEPT.locked();
            let kept = kept.get_or_insert_with(HashMap::new);
            if kept.len() > 5000 {
                kept.retain(|_, (at, d)| fresh(at, d));
            }
            for id in missing.iter().filter(|id| !answer.pending.contains(id)) {
                kept.insert(id.clone(), (Instant::now(), answer.items.iter().find(|d| d.world_id == *id).cloned()));
            }
        }
    }
    let kept = KEPT.locked();
    for f in items.iter_mut() {
        if let Some((_, Some(d))) = kept.as_ref().and_then(|k| k.get(&f.world.world_id)) {
            f.vrc_search = Some(d.clone());
        }
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn words(v: &Value, k: &str, max: usize) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(|x| g::label(x, 40)).filter(|x| !x.is_empty()).take(max).collect())
        .unwrap_or_default()
}

fn https(v: &Value, k: &str, prefix: &str) -> Option<String> {
    let u = s(v, k);
    (u.starts_with(prefix) && u.len() <= 512 && !u.chars().any(|c| c.is_control() || c.is_whitespace())).then_some(u)
}

pub fn is_world_id(s: &str) -> bool {
    s.len() <= 70 && s.strip_prefix("wrld_").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// One world of an answer; none without a world id.
pub fn parse_world(v: &Value) -> Option<Found> {
    let id = s(v, "world_id");
    if !is_world_id(&id) {
        return None;
    }
    let count = |k: &str| v.get(k).and_then(Value::as_u64);
    let data = WorldData {
        themes: words(v, "themes", 5),
        languages: words(v, "languages", 6),
        creator_languages: words(v, "creator_languages", 6),
        platforms: words(v, "platforms", 3),
        visits: count("visits"),
        favorites: count("favorites"),
        vf_ratio: v.get("vf_ratio").and_then(Value::as_f64).filter(|r| r.is_finite() && *r >= 0.0),
        url: https(v, "vrc_search_url", SITE).unwrap_or_else(|| format!("{SITE}worlds/{id}/")),
        because: words(v, "because", 3),
        shared_themes: words(v, "shared_themes", 5),
        world_id: id.clone(),
    };
    let author = Some(s(v, "author")).filter(|a| !a.is_empty()).or_else(|| Some(s(v, "authorName")).filter(|a| !a.is_empty())).map(|a| g::label(&a, 64));
    let picture = https(v, "thumbnail", "https://").or_else(|| https(v, "image", "https://"));
    let world = World {
        world_id: id,
        name: g::label(&s(v, "name"), 128),
        author_name: author,
        description: Some(g::text(&s(v, "description"), 2000)).filter(|d| !d.is_empty()),
        thumbnail_url: picture,
        capacity: v.get("capacity").and_then(Value::as_u64).map(|c| c.min(1000) as u32),
        visits: data.visits,
        favorites: data.favorites,
        ..Default::default()
    };
    Some(Found { world, data })
}

fn items(v: &Value) -> Vec<Found> {
    v.get("items").and_then(Value::as_array).map(|a| a.iter().take(50).filter_map(parse_world).collect()).unwrap_or_default()
}

/// A recommendation's wishes and filters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Like {
    /// Worlds liked (up to 10).
    pub worlds: Vec<String>,
    /// Themes to see more of ("cozy", "rain").
    pub themes: Vec<String>,
    /// 0: shared themes only; 1: the same players' favourites only.
    pub mix: Option<f32>,
}

fn list_param(items: &[String], max: usize, ok: impl Fn(&str) -> bool) -> String {
    items.iter().map(|t| t.trim()).filter(|t| !t.is_empty() && !t.contains(',') && ok(t)).take(max).collect::<Vec<_>>().join(",")
}

impl Api {
    fn vrc_search_get(&self, token: &str, path: &str, query: &[(&str, String)]) -> anyhow::Result<Value> {
        let mut r = self.agent().get(&self.url(&format!("n4n0/vrc-search/{path}"))).header("Authorization", &format!("Bearer {token}"));
        for (k, v) in query.iter().filter(|(_, v)| !v.is_empty()) {
            r = r.query(*k, v);
        }
        crate::community::answer(r.call()?)
    }

    /// What VRC Search adds to these worlds (up to 100), as Orbiters has it.
    pub fn vrc_search_worlds(&self, token: &str, ids: &[String]) -> anyhow::Result<Worlds> {
        let ids = list_param(ids, 100, is_world_id);
        anyhow::ensure!(!ids.is_empty(), "no world to ask about"); // i18n: not shown (never reaches a person: callers ask with ids)
        let v = self.vrc_search_get(token, "worlds", &[("ids", ids)])?;
        let pending = v.get("pending").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).filter(|i| is_world_id(i)).map(str::to_string).collect()).unwrap_or_default();
        Ok(Worlds { items: items(&v).into_iter().map(|f| f.data).collect(), pending })
    }

    /// VibeDive: worlds in the vibe of these, with themes to see more of.
    pub fn vrc_search_like(&self, token: &str, like: &Like) -> anyhow::Result<Vec<Found>> {
        let mix = like.mix.map(|m| format!("{:.2}", m.clamp(0.0, 1.0))).unwrap_or_default();
        let theme_ok = |t: &str| t.chars().count() <= 40;
        let v = self.vrc_search_get(token, "worlds/recommend", &[("ids", list_param(&like.worlds, 10, is_world_id)), ("themes", list_param(&like.themes, 5, theme_ok)), ("mix", mix)])?;
        Ok(items(&v))
    }

    /// VRC Search's own world search: names, topics and concepts ("cozy rain"), themes.
    pub fn vrc_search_find(&self, token: &str, query: &str, themes: &[String]) -> anyhow::Result<Vec<Found>> {
        let q: String = query.trim().chars().take(200).collect();
        let v = self.vrc_search_get(token, "worlds/search", &[("q", q), ("themes", list_param(themes, 5, |t| t.chars().count() <= 40))])?;
        Ok(items(&v))
    }

    /// The public group events of the next days, as Orbiters read them once for everyone (the Events tab's VRC Search).
    pub fn vrc_search_events(&self, token: &str) -> anyhow::Result<Vec<crate::event_sources::Listed>> {
        let v = self.vrc_search_get(token, "events", &[])?;
        Ok(v.get("items").and_then(Value::as_array).map(|a| a.iter().take(500).filter_map(crate::event_sources::parse_vrc_search_item).collect()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const W1: &str = "wrld_00000000-0000-4000-8000-000000000001";

    #[test]
    fn a_world_is_read_and_cleaned() {
        let v = json!({"world_id": W1, "name": "Rainy\u{202e} Café", "author": "Pretend Builder", "description": "Soft rain\nand tea", "themes": ["cozy", "rain", "", "cafe", "night", "jazz", "extra"],
            "languages": ["eng"], "platforms": ["windows", "android"], "visits": 12000, "favorites": 900, "vf_ratio": 0.075, "capacity": 32,
            "thumbnail": "https://files.example.invalid/t.png", "vrc_search_url": "javascript:alert(1)", "because": ["Moonlit Library"], "shared_themes": ["cozy"]});
        let f = parse_world(&v).unwrap();
        assert_eq!((f.world.name.as_str(), f.world.author_name.as_deref(), f.world.capacity), ("Rainy Café", Some("Pretend Builder"), Some(32)));
        assert_eq!(f.data.themes, vec!["cozy", "rain", "cafe", "night", "jazz"]);
        assert_eq!((f.data.visits, f.data.favorites, f.data.vf_ratio), (Some(12000), Some(900), Some(0.075)));
        assert_eq!(f.data.url, format!("https://search.vrcwwt.com/worlds/{W1}/"), "only a link to VRC Search itself");
        assert_eq!((f.data.because.clone(), f.data.shared_themes.clone()), (vec!["Moonlit Library".to_string()], vec!["cozy".to_string()]));
        assert!(parse_world(&json!({"world_id": "wrld_../x", "name": "x"})).is_none());
        let recommended = parse_world(&json!({"world_id": W1, "name": "x", "authorName": "Someone", "image": "https://files.example.invalid/i.png"})).unwrap();
        assert_eq!((recommended.world.author_name.as_deref(), recommended.world.thumbnail_url.as_deref()), (Some("Someone"), Some("https://files.example.invalid/i.png")));
    }

    /// Through Orbiters only, with the member's credential, the ids and wishes as query values; Orbiters' refusal read.
    #[test]
    fn orbiters_is_asked_and_its_answers_read() {
        let world = r#"{"items":[{"world_id":"wrld_00000000-0000-4000-8000-000000000001","name":"Rainy Cafe","themes":["cozy"]}],"pending":["wrld_00000000-0000-4000-8000-000000000002"],"attribution":{}}"#;
        let (api, server) = crate::account::tests::serve(vec![("200 OK", world), ("200 OK", world), ("404 Not Found", r#"{"code":"disabled","message":"off"}"#), ("200 OK", r#"{"items":[{"calendar_id":"cal_1","title":"Quiz","starts_at":"2026-12-03T20:00:00Z"}]}"#)]);
        let ids = vec![W1.to_string(), "wrld_00000000-0000-4000-8000-000000000002".to_string(), "not one".to_string()];
        let w = api.vrc_search_worlds("orbit-test", &ids).unwrap();
        assert_eq!((w.items.len(), w.items[0].themes.clone(), w.pending.len()), (1, vec!["cozy".to_string()], 1));
        let like = api.vrc_search_like("orbit-test", &Like { worlds: vec![W1.into()], themes: vec!["rain".into(), "a,b".into()], mix: Some(0.3) }).unwrap();
        assert_eq!(like[0].world.name, "Rainy Cafe");
        assert_eq!(Why::of(&api.vrc_search_find("orbit-test", "cozy rain", &[]).unwrap_err()), Why::Off);
        assert_eq!(api.vrc_search_events("orbit-test").unwrap().len(), 1);
        let asked = server.join().unwrap();
        assert!(asked[0].starts_with("GET /n4n0/vrc-search/worlds?ids=wrld_00000000-0000-4000-8000-000000000001%2Cwrld_00000000-0000-4000-8000-000000000002 "), "{}", asked[0]);
        assert!(asked.iter().all(|a| a.contains("Bearer orbit-test")));
        assert!(asked[1].starts_with("GET /n4n0/vrc-search/worlds/recommend?ids=") && asked[1].contains("themes=rain&") && asked[1].contains("mix=0.30"), "{}", asked[1]);
        assert!(asked[2].starts_with("GET /n4n0/vrc-search/worlds/search?q=cozy+rain") || asked[2].starts_with("GET /n4n0/vrc-search/worlds/search?q=cozy%20rain"), "{}", asked[2]);
        assert!(asked[3].starts_with("GET /n4n0/vrc-search/events "));
    }

    #[test]
    fn why_is_read_from_orbiters_answer() {
        let refused = |status: u16, code: &str| anyhow::Error::from(Refused { status, code: Some(code.into()), message: "said".into() });
        assert_eq!(Why::of(&refused(404, "disabled")), Why::Off);
        assert_eq!(Why::of(&refused(401, "unauthorized")), Why::SignIn);
        assert_eq!(Why::of(&refused(503, "paused")), Why::Paused);
        assert_eq!(Why::of(&refused(503, "busy")), Why::Busy(60));
        assert_eq!(Why::of(&refused(502, "unavailable")), Why::Unreachable("said".into()));
        assert_eq!(list_param(&[W1.into(), "wrld_a,wrld_b".into(), "nope".into()], 10, is_world_id), W1);
    }
}
