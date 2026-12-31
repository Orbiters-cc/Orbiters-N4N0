//! The 3D captures of worlds the overlay can show: the listing the VRChat world viewer reads (Orbiters'
//! `GET /maps/vrchat/previews`, contracts `Docs/splat-tree.md`), searched like its menu does (world, author or sharer
//! containing what is typed), with each world's VRChat numbers and its feedback for everyone (likes, labels, comments:
//! contracts `Docs/world-feedback.md`, For VRChat worlds), a capture shared with some players only listed for them, and
//! a capture's files: the slot's PC tree and sky map at the public storage addresses the world loads (production), or
//! the API's web `.splat` and sky map of the preview elsewhere (a development server publishes its slots to storage the
//! app has no address for).

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use super::cache::{Disk, Validators};
use super::stereo::{self, StartView, V3};
use orbiters_core::account::{Api, ApiError, Server};
use orbiters_core::transfer::Ended;
use orbiters_reconstruct::gaussians::Gaussians;
use orbiters_reconstruct::sky::SkyMap;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where production's slots are published.
const PUBLIC_FILES: &str = "https://files.orbiters.cc/";
/// Bytes a capture's file holds at most (a PC tree of 2 097 152 splats and its boxes).
const MAX_FILE: u64 = 72 << 20;
/// The listing is read again after this long, when the panel opens.
const LISTING_FOR: Duration = Duration::from_secs(60);

/// A world the panel lists: a 3D capture of it, as the listing gives it, or (`capture` false) a VRChat world without one
/// shown, as a search or one of VRChat's lists found it ([`Entry::world`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// A 3D capture (its listing id, slot and files): shown around the person. Otherwise a world's page only.
    pub capture: bool,
    /// The VRChat slot its files are published at (production's storage), when it holds one.
    pub slot: Option<u32>,
    /// Names the upload: its files carry the same.
    pub key: u32,
    pub id: u64,
    pub world_id: String,
    pub name: String,
    pub author: Option<String>,
    /// The world's description on VRChat (cut to 400 characters by the listing).
    pub description: String,
    /// Who shared it.
    pub uploader: Option<String>,
    /// The PC tree's splats.
    pub splats: u32,
    pub view: StartView,
    pub sky: bool,
    /// Shared by the world's own author.
    pub official: bool,
    /// When it was captured (RFC 3339).
    pub captured_at: Option<String>,
    /// The world's numbers on VRChat.
    pub capacity: Option<u32>,
    pub visits: Option<u64>,
    pub favorites: Option<u64>,
    /// Members' pictures of the world on Orbiters.
    pub pictures: u32,
    /// Shared with some players only (their VRChat names): the listing is public, so the viewer keeps it to them, as
    /// the world does.
    pub only_for: Option<Vec<String>>,
    /// The world's feedback for everyone, as the listing gives it (the server's, at most 30 s old then).
    pub feedback: Aggregate,
    /// Its picture on VRChat, when the list that found it said (a capture's comes with its world's page).
    pub thumbnail: Option<String>,
    /// VRChat's tags of it, when the list said.
    pub tags: Vec<String>,
    /// People in it now, when VRChat said.
    pub occupants: Option<u32>,
    /// How smoothly VRChat runs there, when Orbiters' answer said.
    pub performance: Option<orbiters_core::maps::WorldPerformance>,
    /// Orbiters has a 3D preview of it (the Map explorer's answer), though not one the overlay lists.
    pub preview: bool,
    /// Unix seconds of the person's latest visit, and how many visits (the Visited list).
    pub visited: Option<(u64, usize)>,
    /// The person entered an instance of it: VRChat's logs here or the local history (N4N0's and what Home imported), batch 1215.
    pub entered: bool,
    /// The person looked at its details for 2 s or more before (Worlds in 3D, the local history), batch 1215.
    pub seen: bool,
    /// The search (lower case) that found it: it stays a result of that search whatever its name.
    pub found_by: Option<String>,
    /// What VRC Search adds (its themes, languages, numbers), through Orbiters, when it was had (batch 1202 round 2).
    pub vrc_search: Option<orbiters_core::vrc_search::WorldData>,
    /// Lower-case text a search looks in: the world, its author and the sharer.
    search: String,
    /// A capture on this computer: its session, read from there and not downloaded.
    pub local: Option<std::path::PathBuf>,
}

/// Ids of worlds without a capture have this bit (the listing's ids are a database's, far under it).
pub const WORLD_BIT: u64 = 1 << 63;

/// The id of the world `world_id` as an entry without a capture: stable, never a capture's.
pub fn world_entry_id(world_id: &str) -> u64 {
    // FNV-1a: the same id in every run (the panel keeps a selection by it).
    let hash = world_id.to_ascii_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    WORLD_BIT | (hash >> 1)
}

/// A world's likes, labels (highest count first, then the list's order) and comments for everyone, with its newest
/// comments: (by, text, RFC 3339).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aggregate {
    pub likes: u32,
    pub labels: Vec<(String, u32)>,
    pub comments: u32,
    pub recent: Vec<(String, String, Option<String>)>,
}

impl Aggregate {
    pub fn label(&self, id: &str) -> u32 {
        self.labels.iter().find(|l| l.0 == id).map_or(0, |l| l.1)
    }
}

impl Entry {
    /// A world without a capture the overlay lists, as a list found it (`found_by`: the search that did), with what
    /// Orbiters says of it for everyone (`feedback`).
    pub fn world(found: &orbiters_core::maps::FoundWorld, found_by: Option<&str>, feedback: Aggregate) -> Self {
        let w = &found.world;
        // VRC Search's themes are looked in too: "rain" finds a world of rain among those listed.
        let themes = found.vrc_search.as_ref().map(|v| v.themes.join(" ")).unwrap_or_default();
        let search = format!("{}\n{}\n{}", w.name, w.author_name.as_deref().unwrap_or(""), themes).to_lowercase();
        Self {
            capture: false,
            slot: None,
            key: 0,
            id: world_entry_id(&w.world_id),
            world_id: w.world_id.clone(),
            name: w.name.clone(),
            author: w.author_name.clone(),
            description: w.description.clone().unwrap_or_default(),
            uploader: None,
            splats: 0,
            view: StartView { position: [0.0, 1.6, 0.0], target: [0.0, 1.6, -1.0], floor: None, eye_height: None },
            sky: false,
            official: false,
            captured_at: None,
            capacity: w.capacity.filter(|c| *c > 0),
            visits: w.visits,
            favorites: w.favorites,
            pictures: found.pictures.min(u32::MAX as usize) as u32,
            only_for: None,
            feedback,
            thumbnail: w.thumbnail_url.clone().or_else(|| w.image_url.clone()),
            tags: w.tags.clone(),
            occupants: found.occupants,
            performance: w.performance.clone().filter(|p| p.fps > 0),
            preview: found.preview,
            visited: None,
            entered: false,
            seen: false,
            found_by: found_by.map(|q| q.trim().to_lowercase()),
            vrc_search: found.vrc_search.clone(),
            search,
            local: None,
        }
    }

    /// A capture of this computer's gallery, for the 3D view. `changed` tells its results apart: made again, it is read again.
    pub fn local(dir: std::path::PathBuf, name: String, changed: u64) -> Self {
        let id = dir.to_string_lossy().to_ascii_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        Self {
            capture: true,
            slot: None,
            key: changed as u32,
            // Neither a listing's id nor a world's.
            id: (id >> 2) | (1 << 62),
            world_id: String::new(),
            search: name.to_lowercase(),
            name,
            author: None,
            description: String::new(),
            uploader: None,
            splats: 0,
            view: StartView { position: [0.0, 1.6, 0.0], target: [0.0, 1.6, -1.0], floor: None, eye_height: None },
            sky: false,
            official: false,
            captured_at: None,
            capacity: None,
            visits: None,
            favorites: None,
            pictures: 0,
            only_for: None,
            feedback: Aggregate::default(),
            thumbnail: None,
            tags: Vec::new(),
            occupants: None,
            performance: None,
            preview: false,
            visited: None,
            entered: false,
            seen: false,
            found_by: None,
            vrc_search: None,
            local: Some(dir),
        }
    }

    /// A friend's capture shown to this player (`controller/shared_view.rs`): the file the service downloaded signed in
    /// (never from a public address), shown from its start view. Its id is neither a listing's nor a world's nor a
    /// session's.
    pub fn shared(file: std::path::PathBuf, capture: u64, revision: u64, name: String, view: StartView) -> Self {
        let mut entry = Self::local(file, name, revision);
        entry.id = (capture & ((1 << 60) - 1)) | (1 << 61);
        entry.view = view;
        entry
    }

    /// Whether it is a friend's shared capture ([`Self::shared`]).
    pub fn is_shared(&self) -> bool {
        self.id & (3 << 61) == 1 << 61
    }

    /// Whether `query` finds its world's name, its author's or its sharer's however they are written
    /// ([`orbiters_core::search`]), or found it.
    pub fn matches(&self, query: &str) -> bool {
        self.matches_query(&orbiters_core::search::Query::new(query), query)
    }

    /// [`Entry::matches`] with the query folded once for a whole list; `typed` is what was typed.
    pub fn matches_query(&self, q: &orbiters_core::search::Query, typed: &str) -> bool {
        q.matches_any(self.search.split('\n')) || self.found_by.as_deref() == Some(typed.trim().to_lowercase().as_str())
    }

    /// Whether the player whose VRChat name is `me` may see it: everyone, or one of those it is shared with.
    pub fn for_player(&self, me: Option<&str>) -> bool {
        match &self.only_for {
            None => true,
            Some(names) => me.is_some_and(|me| names.iter().any(|n| n.trim().eq_ignore_ascii_case(me.trim()))),
        }
    }
}

#[derive(Deserialize)]
struct Listing {
    previews: Vec<RawEntry>,
    /// Read world by world: one shaped otherwise is left out, never the listing.
    #[serde(default)]
    feedback: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEntry {
    slot: Option<u32>,
    key: u64,
    id: u64,
    world_id: String,
    name: String,
    author: Option<String>,
    #[serde(default)]
    description: Option<String>,
    uploader: Option<String>,
    #[serde(default)]
    splats: RawSplats,
    view: RawView,
    #[serde(default)]
    sky: bool,
    #[serde(default)]
    official: bool,
    #[serde(default)]
    captured_at: Option<String>,
    #[serde(default)]
    capacity: Option<f64>,
    #[serde(default)]
    visits: Option<f64>,
    #[serde(default)]
    favorites: Option<f64>,
    #[serde(default)]
    pictures: Option<f64>,
    #[serde(default)]
    shared: bool,
    #[serde(default, rename = "for")]
    only_for: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
struct RawSplats {
    pc: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawView {
    position: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    floor: Option<f32>,
    eye_height: Option<f32>,
}

/// A world's feedback in the listing (`{ likes, labels: { id: count }, comments, recent: [{ by, text, at }] }`).
fn aggregate(v: &serde_json::Value) -> Aggregate {
    let whole = |v: Option<&serde_json::Value>| count(v.and_then(|n| n.as_f64())).map_or(0, |n| n.min(u32::MAX as u64) as u32);
    let order = |id: &str| orbiters_contracts::world_feedback::labels().iter().position(|l| l.id == id).unwrap_or(usize::MAX);
    let mut labels: Vec<(String, u32)> = v
        .get("labels")
        .and_then(|l| l.as_object())
        .map(|m| m.iter().map(|(id, n)| (id.clone(), whole(Some(n)))).filter(|l| l.1 > 0).collect())
        .unwrap_or_default();
    labels.sort_by(|a, b| b.1.cmp(&a.1).then(order(&a.0).cmp(&order(&b.0))));
    let text = |c: &serde_json::Value, k: &str| c.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let recent = v
        .get("recent")
        .and_then(|r| r.as_array())
        .map(|r| r.iter().filter_map(|c| Some((text(c, "by").unwrap_or_default(), text(c, "text")?, text(c, "at")))).collect())
        .unwrap_or_default();
    Aggregate { likes: whole(v.get("likes")), labels, comments: whole(v.get("comments")), recent }
}

/// A count the server may send as a decimal, or not at all.
fn count(n: Option<f64>) -> Option<u64> {
    n.filter(|n| n.is_finite() && *n >= 0.0).map(|n| n.round() as u64)
}

/// The listing's entries that have a start view (newest first, as listed).
pub fn parse(json: &str) -> anyhow::Result<Vec<Entry>> {
    let listing: Listing = serde_json::from_str(json)?;
    let feedback: HashMap<String, Aggregate> = listing.feedback.iter().map(|(world, v)| (world.to_ascii_lowercase(), aggregate(v))).collect();
    Ok(listing
        .previews
        .into_iter()
        .filter_map(|r| {
            let (position, target) = (r.view.position?, r.view.target?);
            let search = format!("{}\n{}\n{}", r.name, r.author.as_deref().unwrap_or(""), r.uploader.as_deref().unwrap_or("")).to_lowercase();
            let feedback = feedback.get(&r.world_id.to_ascii_lowercase()).cloned().unwrap_or_default();
            Some(Entry {
                capture: true,
                slot: r.slot,
                key: r.key as u32,
                id: r.id,
                world_id: r.world_id,
                name: r.name,
                author: r.author,
                description: r.description.unwrap_or_default(),
                uploader: r.uploader,
                splats: r.splats.pc.unwrap_or(0),
                view: StartView { position, target, floor: r.view.floor, eye_height: r.view.eye_height },
                sky: r.sky,
                official: r.official,
                captured_at: r.captured_at,
                capacity: count(r.capacity).map(|n| n.min(u32::MAX as u64) as u32),
                visits: count(r.visits),
                favorites: count(r.favorites),
                pictures: count(r.pictures).map_or(0, |n| n.min(u32::MAX as u64) as u32),
                only_for: r.shared.then(|| r.only_for.unwrap_or_default()),
                feedback,
                thumbnail: None,
                tags: Vec::new(),
                occupants: None,
                performance: None,
                preview: true,
                visited: None,
                entered: false,
                seen: false,
                found_by: None,
                vrc_search: None,
                search,
                local: None,
            })
        })
        .collect())
}

/// Orbiters' feedback for everyone on the worlds given some lately (`GET /maps/vrchat/feedback`: `{ feedback: { world:
/// { likes, labels, comments, recent } } }`), by world id in lower case: a world without a capture shows it too.
pub fn parse_feedback(json: &str) -> anyhow::Result<HashMap<String, Aggregate>> {
    #[derive(Deserialize)]
    struct All {
        #[serde(default)]
        feedback: HashMap<String, serde_json::Value>,
    }
    let all: All = serde_json::from_str(json)?;
    Ok(all.feedback.iter().filter(|(_, v)| v.is_object()).map(|(world, v)| (world.to_ascii_lowercase(), aggregate(v))).collect())
}

/// Where the listing and the files come from: the app's server (or `ORBITERS_PUBLIC_API`, as the window's public reads),
/// and production's public storage when that is the server; the files downloaded kept on disk ([`super::cache`]).
#[derive(Clone)]
pub struct Source {
    api: Api,
    files: Option<String>,
    disk: Option<Arc<Disk>>,
    /// The environment it reads (none for a server named by `ORBITERS_PUBLIC_API`): another one chosen since, and
    /// what it listed is the other's ([`Source::is_current`]).
    server: Option<Server>,
}

impl Source {
    pub fn current() -> Self {
        let disk = Some(Arc::new(Disk::in_cache()));
        match std::env::var("ORBITERS_PUBLIC_API") {
            Ok(base) if !base.is_empty() => Self { api: Api::at(&base), files: None, disk, server: None },
            _ => {
                let server = Server::current();
                Self { api: Api::new(server), files: (server == Server::Production).then(|| PUBLIC_FILES.to_string()), disk, server: Some(server) }
            }
        }
    }

    /// Whether it reads the environment chosen now (CORE2-13: after a switch, the listing and its downloads are made
    /// again from the other server, never one server's listing with the other's files).
    pub fn is_current(&self) -> bool {
        self.server.is_none_or(|s| s == Server::current())
    }

    /// An address the API gave, relative to it or whole.
    pub fn absolute(&self, url: &str) -> String {
        if url.starts_with("https://") || url.starts_with("http://") {
            url.to_string()
        } else {
            self.api.url(url)
        }
    }

    pub fn listing(&self) -> anyhow::Result<Vec<Entry>> {
        let listed = self.list()?;
        self.light_copies_follow(&listed);
        Ok(listed)
    }

    /// The list alone, with nothing made of it.
    fn list(&self) -> anyhow::Result<Vec<Entry>> {
        if cfg!(test) && self.server.is_some() {
            anyhow::bail!("no network listing in tests"); // i18n: not shown (a test's refusal)
        }
        let response = self.api.agent().get(&self.api.url("maps/vrchat/previews")).call()?;
        let status = response.status().as_u16();
        let text = response.into_body().with_config().limit(16 << 20).read_to_string()?;
        if !(200..300).contains(&status) {
            return Err(answered(Answered { url: None, status }));
        }
        parse(&text)
    }

    /// Orbiters' feedback for everyone on the worlds given some lately ([`parse_feedback`]).
    pub fn all_feedback(&self) -> anyhow::Result<HashMap<String, Aggregate>> {
        if cfg!(test) && self.server.is_some() {
            anyhow::bail!("no network listing in tests"); // i18n: not shown (a test's refusal)
        }
        let response = self.api.agent().get(&self.api.url("maps/vrchat/feedback")).call()?;
        let status = response.status().as_u16();
        let text = response.into_body().with_config().limit(8 << 20).read_to_string()?;
        if !(200..300).contains(&status) {
            return Err(answered(Answered { url: None, status }));
        }
        parse_feedback(&text)
    }

    /// Downloads `entry`'s splats and sky map, `progress` counting bytes (and their total once known).
    /// Downloads `entry`'s splats and sky map (or takes the files kept on disk), `progress` counting bytes (and their
    /// total once known).
    pub fn download(&self, entry: &Entry, progress: &Progress) -> anyhow::Result<Capture> {
        // Tests never reach the network or this computer's kept files through here (memory: tests never touch real folders).
        if cfg!(test) {
            anyhow::bail!("no download in tests"); // i18n: not shown (a test's refusal)
        }
        let key = super::cache::Key::of(entry);
        let (g, sky) = match (&self.files, entry.slot) {
            (Some(files), Some(slot)) => {
                let name = key.file("pc");
                let tree = self.fetch_kept(&format!("{files}public/vrchat/slots/{slot}/pc"), &name, progress)?;
                progress.check()?;
                let tree = tree_of(&tree, entry.key).inspect_err(|_| self.forget(&name))?;
                let g = tree.leaf_splats();
                progress.check()?;
                let sky = entry.sky.then(|| self.fetch_kept(&format!("{files}public/vrchat/slots/{slot}/sky.jpg"), &key.file("sky"), &progress.linked()).ok()).flatten();
                self.light_copy(entry, tree, sky.clone());
                (g, sky)
            }
            _ => {
                let name = key.file("splat");
                let bytes = self.fetch_kept(&self.api.url(&format!("maps/previews/{}/splat", entry.id)), &name, progress)?;
                progress.check()?;
                let g = orbiters_reconstruct::web::read_splat(&bytes).inspect_err(|_| self.forget(&name))?;
                drop(bytes);
                let sky = entry
                    .sky
                    .then(|| self.fetch_kept(&self.api.url(&format!("maps/previews/{}/sky.jpg", entry.id)), &key.file("sky"), &progress.linked()).ok())
                    .flatten();
                (g, sky)
            }
        };
        progress.stage.store(STAGE_PREPARING, Ordering::Relaxed);
        progress.check()?;
        let sky = sky.and_then(|bytes| sky_map(&bytes).map_err(|e| log_warn!("3D worlds: sky map of {}: {e:#}", entry.name, e = e)).ok());
        Ok(Capture::new(g, sky, entry.view))
    }

    /// `entry`'s light copy, for the show while VRChat starts, beside what is shown now ([`super::light`]).
    fn light_copy(&self, entry: &Entry, tree: orbiters_reconstruct::tree::Tree, sky: Option<Vec<u8>>) {
        let (Some(disk), true) = (self.disk.clone(), super::light::for_everyone(entry)) else { return };
        let entry = entry.clone();
        std::thread::Builder::new().name("3d-worlds-light".into()).spawn(move || {
            let sky = sky.and_then(|b| sky_map(&b).ok());
            super::light::Lights(&disk).make(&entry, &tree, sky.as_ref());
        }).or_log("a thread could not be started");
    }

    /// The list was read: the light copies follow it, and the pictures kept from before get theirs, one at a time in the background.
    fn light_copies_follow(&self, listed: &[Entry]) {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Some(disk) = self.disk.clone() else { return };
        let listed = listed.to_vec();
        std::thread::Builder::new().name("3d-worlds-lights".into()).spawn(move || {
            let Some(_one) = ONE.try_locked() else { return };
            let lights = super::light::Lights(&disk);
            lights.keep_only(&listed);
            lights.catch_up(&listed, &|| super::light::SHOWING.load(std::sync::atomic::Ordering::Relaxed) > 0);
        }).or_log("a thread could not be started");
    }

    /// Light copies for a start that has not come yet, here and now: those the list allows of the pictures kept, and where that makes fewer than
    /// [`super::light::STARTERS`], a few public ones are fetched for it. It ends as soon as `stop` says so. Whether there are enough now;
    /// the failure where Orbiters was away for some of them.
    pub fn light_copies_made(&self, fetch: bool, stop: &dyn Fn() -> bool) -> anyhow::Result<bool> {
        let Some(disk) = &self.disk else { return Ok(false) };
        let listed = self.list()?;
        let lights = super::light::Lights(disk);
        lights.keep_only(&listed);
        lights.catch_up(&listed, stop);
        let have = lights.names();
        let mut away = None;
        if fetch {
            for e in super::light::starters(&listed, &have) {
                if stop() {
                    break;
                }
                match self.fetch_light(e) {
                    Err(e) if crate::controller::streak::away(&e) => away = Some(e),
                    fetched => fetched.or_log("a picture for the launch screen was not fetched"),
                }
            }
        }
        match away {
            Some(e) if lights.names().len() < super::light::STARTERS => Err(e),
            _ => Ok(lights.names().len() >= super::light::STARTERS),
        }
    }

    /// `entry`'s files, kept as a download's, and its light copy.
    fn fetch_light(&self, entry: &Entry) -> anyhow::Result<()> {
        if cfg!(test) {
            anyhow::bail!("no download in tests"); // i18n: not shown (a test's refusal)
        }
        let (Some(files), Some(slot), Some(disk)) = (&self.files, entry.slot, &self.disk) else { return Ok(()) };
        let (key, progress) = (super::cache::Key::of(entry), Progress::default());
        let name = key.file("pc");
        let tree = self.fetch_kept(&format!("{files}public/vrchat/slots/{slot}/pc"), &name, &progress)?;
        let tree = tree_of(&tree, entry.key).inspect_err(|_| self.forget(&name))?;
        let sky = entry.sky.then(|| self.fetch_kept(&format!("{files}public/vrchat/slots/{slot}/sky.jpg"), &key.file("sky"), &progress).ok()).flatten();
        super::light::Lights(disk).make(entry, &tree, sky.and_then(|b| sky_map(&b).ok()).as_ref());
        Ok(())
    }

    /// Whether there is something about the light copies the list has to say: which of those made everyone may still see, and which of the
    /// pictures kept from before may have one.
    pub fn light_copies_wait(&self) -> bool {
        let Some(disk) = &self.disk else { return false };
        let names = disk.names();
        names.iter().any(|n| n.ends_with("-light") || n.ends_with("-pc"))
    }

    fn forget(&self, name: &str) {
        if let Some(disk) = &self.disk {
            disk.remove(name);
        }
    }

    /// The file at `url`: the one kept on disk as `name` when it is still the storage's (asked when the storage said
    /// how, a `304` sending nothing; trusted otherwise, its name being its upload's), else downloaded and kept.
    fn fetch_kept(&self, url: &str, name: &str, progress: &Progress) -> anyhow::Result<Vec<u8>> {
        let Some(disk) = self.disk.as_deref() else { return self.fetch(url, progress).map(|(bytes, _)| bytes) };
        if let Some((bytes, validators)) = disk.read(name).filter(|(_, v)| v.url == url) {
            let still = !validators.askable()
                || match self.unchanged(url, &validators) {
                    Ok(same) => same,
                    Err(e) if refused(&e) => return Err(e),
                    // Unreachable: what was kept is the listing's upload all the same.
                    Err(_) => true,
                };
            if still {
                disk.touch(name);
                progress.total.store(bytes.len() as u64, Ordering::Relaxed);
                progress.read.store(bytes.len() as u64, Ordering::Relaxed);
                return Ok(bytes);
            }
        }
        let (bytes, validators) = self.fetch(url, progress)?;
        disk.write(name, &bytes, &validators);
        Ok(bytes)
    }

    /// Whether `kept` is still what the storage has at `url`.
    fn unchanged(&self, url: &str, kept: &Validators) -> anyhow::Result<bool> {
        let mut request = self.api.get_transfer(url);
        if let Some(etag) = &kept.etag {
            request = request.header("If-None-Match", etag);
        }
        if let Some(date) = &kept.last_modified {
            request = request.header("If-Modified-Since", date);
        }
        let status = request.call()?.status().as_u16();
        if status != 304 && !(200..300).contains(&status) {
            return Err(answered(Answered { url: Some(url.to_string()), status }));
        }
        Ok(status == 304)
    }

    /// Downloads `url`, with what the storage said of it. A line that is cut or falls silent is taken up where it was,
    /// as every download's ([`orbiters_core::transfer::fetch`]).
    fn fetch(&self, url: &str, progress: &Progress) -> anyhow::Result<(Vec<u8>, Validators)> {
        let to = Coming::new();
        let (api, address) = (self.api.clone(), url.to_string());
        let mut large = None;
        let result = orbiters_core::transfer::fetch(move || api.get_transfer(&address), &to.0, None, &progress.stop, &mut |done, total| {
            if done.max(total.unwrap_or(0)) > MAX_FILE {
                large = Some(done.max(total.unwrap_or(0)));
                progress.stop.store(true, Ordering::Relaxed);
            }
            progress.total.store(total.unwrap_or(0), Ordering::Relaxed);
            progress.read.store(done, Ordering::Relaxed);
        });
        if let Some(total) = large {
            // Nobody left: a sky that is too large does not end its world.
            progress.stop.store(false, Ordering::Relaxed);
            anyhow::bail!("{}", tr!("{url} is {total} bytes", url = url, total = total));
        }
        let etag = result.map_err(|e| match e {
            Ended::Refused(e) => match e.downcast_ref::<ApiError>() {
                Some(a) => answered(Answered { url: Some(url.to_string()), status: a.status }),
                None => e,
            },
            Ended::Stopped => progress.check().err().unwrap_or(Ended::Stopped.into()),
            e => e.into(),
        })?;
        Ok((std::fs::read(&to.0)?, Validators { url: url.to_string(), etag, ..Default::default() }))
    }
}

/// Where a file is written as it comes, gone with this.
struct Coming(std::path::PathBuf);

impl Coming {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        Self(std::env::temp_dir().join(format!("orbiters-world-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))))
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// How a download goes: bytes read, bytes in all (0 until known), and its stage.
#[derive(Default)]
pub struct Progress {
    pub read: AtomicU64,
    pub total: AtomicU64,
    pub stage: AtomicU64,
    /// Whoever waits for it no longer does: the download stops at its next chunk, and nothing is decoded (verify-r15 B2). Shared with [`Progress::linked`].
    pub stop: Arc<AtomicBool>,
}

pub const STAGE_PREPARING: u64 = 1;

/// What a reading stopped by [`Progress::check`] fails with: its reader left, no failure.
const NO_LONGER_WANTED: &str = "no longer wanted"; // i18n: not shown (a stopped load's reason, never drawn)

/// Whether `e` is a reading stopped because nobody waits for it any more ([`Progress::check`]).
pub fn no_longer_wanted(e: &anyhow::Error) -> bool {
    orbiters_core::app_log::fault_of(e).is_some_and(|f| f.what == NO_LONGER_WANTED)
}

impl Progress {
    /// Another count told to stop with this one: a capture's sky, read beside its splats (verify2-r15 S4).
    pub fn linked(&self) -> Progress {
        Progress { stop: self.stop.clone(), ..Default::default() }
    }

    /// Not wanted any more: an error, at once, for the reading to end with ([`no_longer_wanted`]).
    pub fn check(&self) -> anyhow::Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(orbiters_core::app_log::fault(NO_LONGER_WANTED, None, NO_LONGER_WANTED)); // i18n: not shown (a stopped load's reason, never drawn)
        }
        Ok(())
    }
}

/// A server answered with something other than success. An error of its own, as what is done about it must not read its words, which are in the language now.
#[derive(Debug)]
pub struct Answered {
    url: Option<String>,
    pub status: u16,
}

impl std::fmt::Display for Answered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&match &self.url {
            Some(url) => tr!("{url} answered {status}", url = url, status = self.status),
            None => tr!("Orbiters answered {status}", status = self.status),
        })
    }
}

impl std::error::Error for Answered {}

/// [`Answered`] as an error that still downcasts to it, and says its status to the log (batch 1209).
fn answered(a: Answered) -> anyhow::Error {
    orbiters_core::app_log::fault("HTTP status", Some(a.status as i64), a) // i18n: not shown (the log)
}

/// A capture's file was replaced at its slot since the list was read.
#[derive(Debug)]
pub struct Replaced;

impl std::fmt::Display for Replaced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("this capture was replaced on Orbiters: refresh the list"))
    }
}

impl std::error::Error for Replaced {}

/// The server refused (a 4xx), rather than could not be reached.
fn refused(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|cause| cause.downcast_ref::<Answered>()).any(|a| (400..500).contains(&a.status))
}

/// The finest splats of a PC tree (contracts `Docs/splat-tree.md`, version 2): its leaf boxes', in the renderer's
/// coordinates, as their records decode. A file whose key is not `key` was replaced at its slot since the listing; one
/// of version 1 (a capture shared before the 20-byte records) has to be shared again.
pub fn tree_leaves(bytes: &[u8], key: u32) -> anyhow::Result<Gaussians> {
    Ok(tree_of(bytes, key)?.leaf_splats())
}

fn tree_of(bytes: &[u8], key: u32) -> anyhow::Result<orbiters_reconstruct::tree::Tree> {
    anyhow::ensure!(orbiters_reconstruct::tree_file::key(bytes)? == key, Replaced);
    orbiters_reconstruct::tree::Tree::parse(bytes)
}

/// A sky map JPEG (2:1, the world's `sky.jpg`) as the renderer's map: resized to a width that is a multiple of four
/// when it is not, at most 2048 across.
pub fn sky_map(bytes: &[u8]) -> anyhow::Result<SkyMap> {
    let image = image::load_from_memory(bytes)?.to_rgb8();
    let width = (image.width().min(2048) / 4 * 4).max(4);
    let image = if image.width() != width || image.height() != width / 2 {
        image::imageops::resize(&image, width, width / 2, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    Ok(SkyMap { width, rgb: image.pixels().map(|p| p.0.map(|c| c as f32 / 255.0)).collect() })
}

/// A made-up capture of the list, for tests.
#[cfg(test)]
pub(super) fn entry_for_test(id: u64) -> Entry {
    let mut e = Entry::local(std::path::PathBuf::new(), format!("Made-up world {id}"), 7);
    (e.id, e.slot, e.local) = (id, Some(id as u32), None);
    e
}

/// A capture ready to draw: its splats ordered outward from the start eye (the reveal draws the first ones), their
/// distances, its sky map and start view.
pub struct Capture {
    pub gaussians: Gaussians,
    /// Each splat's distance from the start eye, ascending.
    pub distances: Vec<f32>,
    pub sky: Option<SkyMap>,
    /// Sorted to show small ([`Capture::around_subject`]): how far it shows at first.
    small_reach: Option<f32>,
    pub view: StartView,
    /// A first, softer picture of a capture still sharpening (orbiters_core::reconstruction::read_first): what shows it
    /// changes to the final one once that is there.
    pub first: bool,
    /// Two pictures in one, the first giving way to the second where it shows ([`super::light::both`]).
    pub change: Option<Changes>,
}

/// What of a [`Capture`] goes and what comes: its first `split` splats go; its sky goes to `to`.
pub struct Changes {
    pub split: usize,
    pub to: Vec<[f32; 3]>,
    /// When the wave between them is where.
    pub pace: orbiters_reconstruct::change_gpu::Pace,
}

/// The splats of `g` in the order `order` says (a distance and an index each), with what draws them alone: what is for training and for editing (whether a splat is sky, its
/// filter, what the keyframes saw of it: 25 of a splat's 81 bytes) stays empty, which reads as unknown (DOV-5). Exactly as many as kept: pushed one by one, its vectors would hold
/// up to twice that (request 18: the captures kept in memory took 2.6 times what the cache counted).
fn drawn(g: &Gaussians, order: &[(f32, usize)]) -> Gaussians {
    fn of<T: Copy>(v: &[T], order: &[(f32, usize)]) -> Vec<T> {
        order.iter().map(|&(_, i)| v[i]).collect()
    }
    Gaussians {
        means: of(&g.means, order),
        log_scales: of(&g.log_scales, order),
        rotations: of(&g.rotations, order),
        opacity_logits: of(&g.opacity_logits, order),
        colors: of(&g.colors, order),
        ..Gaussians::default()
    }
}

impl Capture {
    pub fn new(g: Gaussians, sky: Option<SkyMap>, view: StartView) -> Self {
        let eye = view.eye();
        let distance = |i: usize| stereo::length(stereo::sub(g.means[i], eye));
        let mut order: Vec<(f32, usize)> = (0..g.len()).filter(|&i| g.is_finite(i)).map(|i| (distance(i), i)).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let sorted = drawn(&g, &order);
        Self { gaussians: sorted, distances: order.into_iter().map(|(d, _)| d).collect(), sky, view, small_reach: None, first: false, change: None }
    }

    /// Two pictures standing over the origin, the first `split` splats of `g` giving way to the others and `from` to `to`
    /// ([`super::light::both`]): in no order, all of them drawn at once.
    pub fn changing(g: Gaussians, from: SkyMap, to: SkyMap, split: usize) -> Self {
        let farthest = g.means.iter().map(|m| stereo::length(*m)).fold(1.0, f32::max);
        let view = StartView { position: [0.0, stereo::DEFAULT_EYE_HEIGHT, 0.0], target: [0.0, stereo::DEFAULT_EYE_HEIGHT, -1.0], floor: Some(0.0), eye_height: None };
        let pace = orbiters_reconstruct::change_gpu::Pace::of([0.0; 3], stereo::DEFAULT_EYE_HEIGHT, [(&g, 0..split), (&g, split..g.len())]);
        Self { distances: vec![farthest; g.len()], gaussians: g, sky: Some(from), view, small_reach: None, first: false, change: Some(Changes { split, to: to.rgb, pace }) }
    }

    /// What to show of it small, from what it holds: what makes a scene of a capture is what stands up in it, and a fixed
    /// distance around what the camera looked at is mostly floor.
    pub fn small_frame(&self) -> SmallFrame {
        let g = &self.gaussians;
        let view = &self.view;
        let target = [view.target[0], view.target[1], -view.target[2]];
        let step = (g.len() / 160_000).max(1);
        // What can be seen: not what is nearly transparent, nor the huge splats of what is far away.
        let points: Vec<V3> = (0..g.len())
            .step_by(step)
            .filter(|&i| g.opacity_logits[i] > 0.0 && g.log_scales[i].iter().all(|s| s.exp() < 0.5))
            .map(|i| g.means[i])
            .collect();
        let flat = |a: V3, b: V3| (a[0] - b[0]).hypot(a[2] - b[2]);
        let near: Vec<f32> = points.iter().filter(|p| flat(**p, target) < 6.0).map(|p| p[1]).collect();
        // The ground: the start view's, unless what is around the subject says otherwise.
        let mut ground = view.ground();
        if near.len() > 400 {
            let mut heights = near.clone();
            heights.sort_by(f32::total_cmp);
            let low = heights[heights.len() / 12];
            if (low - ground).abs() > 0.5 {
                ground = low;
            }
        }
        let mut best = SmallFrame { middle: [target[0], ground + 0.8, target[2]], reach: 3.0, ground };
        let mut best_score = -1.0f32;
        for reach in [1.2f32, 1.6, 2.2, 3.0, 4.0, 5.5, 7.5, 10.0, 14.0, 20.0] {
            let inside: Vec<V3> = points.iter().copied().filter(|p| flat(*p, target) < reach && p[1] > ground - 0.25 && p[1] < ground + reach.max(4.0)).collect();
            if inside.len() < 600 {
                continue;
            }
            let standing: Vec<V3> = inside.iter().copied().filter(|p| p[1] - ground > 0.35).collect();
            if standing.len() < 120 {
                continue;
            }
            let mut heights: Vec<f32> = standing.iter().map(|p| p[1] - ground).collect();
            heights.sort_by(f32::total_cmp);
            // A ceiling is a layer far denser than what stands under it: no one sees in through it.
            let ceiling = ceiling_in(&heights, (view.eye()[1] - ground).max(0.8));
            // The ragged top of what stands, where it fades out in the capture, is cut off clean.
            let top = ceiling.map_or(heights[heights.len() * 9 / 10], |c| (c - 0.15).min(heights[heights.len() * 9 / 10])).max(1.2);
            let tall = heights.iter().copied().filter(|h| *h <= top).max_by(f32::total_cmp).unwrap_or(top).min(top);
            // A ceiling stands for nothing: a stage is chosen by what stands under it, or a plate of bare floor would win.
            let standing: Vec<V3> = standing.into_iter().filter(|p| ceiling.is_none_or(|c| p[1] - ground < c - 0.15)).collect();
            if standing.len() < 120 {
                continue;
            }
            let share = standing.len() as f32 / inside.iter().filter(|p| ceiling.is_none_or(|c| p[1] - ground < c - 0.15)).count() as f32;
            // Much that stands up, that stands high against how wide the plate is, seen from close enough to tell what it is.
            let score = (share / 0.55).min(1.0) * (tall / reach / 0.7).min(1.0) * (standing.len() as f32 / 2500.0).min(1.0) * (1.0 - reach / 40.0);
            if score > best_score {
                best_score = score;
                let n = standing.len() as f32;
                let (sx, sz) = standing.iter().fold((0.0, 0.0), |(x, z), p| (x + p[0] / n, z + p[2] / n));
                // Towards what stands, and still around what the camera looked at.
                let middle = [target[0] + (sx - target[0]) * 0.8, ground + tall * 0.34, target[2] + (sz - target[2]) * 0.8];
                // With some room around it, as a stage has.
                best = SmallFrame { middle, reach: reach * 1.12, ground };
            }
        }
        best
    }

    /// The same capture to show small, around what [`Capture::small_frame`] says, in order of distance across the ground from its middle: what shows at any zoom is a round of the world seen from
    /// above, and all of what is in that round, from its floor to its top (Enzo: "show everything"). Nothing is left out for its height, its size or for lying apart from the rest alone.
    ///
    /// Only its floaters go ([`super::floaters`]): faint large splats and round blobs in nearly empty air, the haze its training left, which small shows as a cloud
    /// over a room and fringes under its floor. They are told by what they are and what is around them, never by where they are: one goes only when the splats
    /// around it, at its own size, cover little of a plane through it, which no surface allows however dark, blurred or high it is. Roofs, walls, floors, railings
    /// and figures keep every splat, and a small or nearly opaque splat never goes.
    pub fn around_subject(&self) -> Self {
        let floating = super::floaters::floating(&self.gaussians);
        self.small_keeping(&floating.iter().map(|f| !f).collect::<Vec<_>>())
    }

    /// [`Capture::around_subject`] with the splats `keep` says (by index), framed on all of them.
    pub fn small_keeping(&self, keep: &[bool]) -> Self {
        let frame = self.small_frame();
        let forward = [self.view.target[0] - self.view.position[0], self.view.target[1] - self.view.position[1], self.view.target[2] - self.view.position[2]];
        let flip = |p: V3| [p[0], p[1], -p[2]];
        let position = flip(frame.middle);
        let view = StartView { position, target: stereo::add(position, forward), floor: Some(frame.ground), eye_height: None };
        let g = &self.gaussians;
        let largest = |i: usize| g.log_scales[i].iter().copied().fold(f32::MIN, f32::max).exp();
        // How far it reaches, its size counted: at any zoom what lies at the rim is what stays inside it.
        let across = |i: usize| (g.means[i][0] - frame.middle[0]).hypot(g.means[i][2] - frame.middle[2]) + largest(i) * 1.5;
        let kept: Vec<usize> = (0..g.len()).filter(|&i| g.is_finite(i) && keep[i]).collect();
        let mut order: Vec<(f32, usize)> = kept.into_iter().map(|i| (across(i), i)).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let sorted = drawn(g, &order);
        Self { gaussians: sorted, distances: order.into_iter().map(|(d, _)| d).collect(), sky: None, view, small_reach: Some(frame.reach), first: self.first, change: None }
    }

    /// What of it to show in a panel's hole, seen from low: how far its middle lies from the start eye across the ground, and how far it reaches from there.
    /// All of what shows small, seen from low, is mostly a strip of floor (round 19's judges, all five). So: around the thickest of what stands in it, and no
    /// farther than shows that from its floor to its top over more than half a hole's height. A capture with nothing standing shows as it does small.
    pub fn hole_frame(&self) -> ([f32; 2], f32) {
        let g = &self.gaussians;
        let (eye, ground, whole) = (self.view.eye(), self.view.ground(), self.small_reach());
        let n = self.within(whole);
        let step = (n / 60_000).max(1);
        let standing: Vec<V3> = (0..n).step_by(step).filter(|&i| g.opacity_logits[i] > 0.0 && g.means[i][1] - ground > 0.35).map(|i| g.means[i]).collect();
        if standing.len() < 80 {
            return ([0.0; 2], whole);
        }
        let mut heights: Vec<f32> = standing.iter().map(|p| p[1] - ground).collect();
        heights.sort_by(f32::total_cmp);
        // Its top: the highest of what stands, short of the stray few over it.
        let top = heights[heights.len() * 19 / 20].max(0.6);
        let reach = (top * HOLE_REACH_PER_HEIGHT).max(0.5);
        if reach >= whole * 0.95 {
            return ([0.0; 2], whole);
        }
        // The thickest of what stands, from the middle of all of it: where most of it is within reach.
        let k = standing.len() as f32;
        let mut middle = standing.iter().fold([0.0f32, 0.0], |a, p| [a[0] + p[0] / k, a[1] + p[2] / k]);
        for _ in 0..8 {
            let inside: Vec<&V3> = standing.iter().filter(|p| (p[0] - middle[0]).hypot(p[2] - middle[1]) < reach).collect();
            if inside.len() < 40 {
                break;
            }
            let k = inside.len() as f32;
            middle = inside.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / k, a[1] + p[2] / k]);
        }
        // No farther out than what shows small holds.
        let moved = [middle[0] - eye[0], middle[1] - eye[2]];
        let (far, limit) = (moved[0].hypot(moved[1]), (whole - reach).max(0.0));
        (if far > limit { [moved[0] * limit / far.max(1e-3), moved[1] * limit / far.max(1e-3)] } else { moved }, reach)
    }

    /// What it shows small at first.
    pub fn small_reach(&self) -> f32 {
        self.small_reach.unwrap_or(3.0)
    }

    /// The splats within `radius` of the start eye (the first ones).
    pub fn within(&self, radius: f32) -> usize {
        self.distances.partition_point(|d| *d <= radius)
    }

    pub fn farthest(&self) -> f32 {
        self.distances.last().copied().unwrap_or(1.0)
    }
}

/// How far a capture in a panel's hole reaches for each metre its standing content is high: what stands then spans a little over 60% of the hole's height, with
/// headroom over its top, its floor clear of the hole's lower edge (the hole's shape, the capture's size in it and the low view, taken together).
const HOLE_REACH_PER_HEIGHT: f32 = 1.45;

/// What of a capture to show small.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallFrame {
    /// Its middle, above the ground, around what stands there.
    pub middle: stereo::V3,
    /// How far across the ground it reaches from there.
    pub reach: f32,
    pub ground: f32,
}

/// How high a ceiling lies, of `heights` above the ground (sorted): the first thin layer above where the camera was holding far
/// more of what is there than the layers under it do.
fn ceiling_in(heights: &[f32], camera: f32) -> Option<f32> {
    const LAYER: f32 = 0.25;
    let layers = (heights.last().copied().unwrap_or(0.0) / LAYER).ceil() as usize + 1;
    let mut count = vec![0u32; layers];
    for h in heights {
        count[(h / LAYER) as usize] += 1;
    }
    let from = ((camera / LAYER) as usize).max(4);
    if layers <= from {
        return None;
    }
    let under = count[2..from].iter().sum::<u32>() as f32 / (from - 2) as f32;
    count.iter().enumerate().skip(from).find(|(_, c)| **c as f32 > under * 2.2).map(|(i, _)| i as f32 * LAYER)
}

#[cfg(test)]
mod stop_tests {
    /// verify2-r15 S4: a capture's sky is read with a count told to stop with its splats'.
    #[test]
    fn a_sky_stops_with_its_capture() {
        let progress = super::Progress::default();
        let sky = progress.linked();
        assert!(sky.check().is_ok());
        progress.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(sky.check().is_err(), "the sky stops with it");
    }

    /// verify-r15 B2: a reading no longer wanted ends before it reads or decodes anything.
    #[test]
    fn a_reading_no_longer_wanted_ends_at_once() {
        let file = std::env::temp_dir().join(format!("orbiters-stopped-{}.splat", std::process::id()));
        std::fs::write(&file, vec![0u8; 64]).unwrap();
        let entry = super::parse(r#"{"previews":[{"slot":1,"key":1,"id":1,"worldId":"wrld_00000000-0000-4000-8000-000000000001","name":"W","author":"a","uploader":"b","view":{"position":[0,1,0],"target":[0,1,1]}}],"feedback":{}}"#).unwrap().remove(0);
        let progress = super::Progress::default();
        progress.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let err = super::read_kept(&entry, &file, &progress).err().expect("stopped");
        assert!(err.to_string().contains("no longer wanted"), "{err:#}");
        let _ = std::fs::remove_file(&file);
    }
}

/// What a kept entry's `local` path holds, as the 3D view takes it: a friend's shared capture file ([`Entry::shared`]),
/// or a session of this computer ([`read_local`]).
pub fn read_kept(entry: &Entry, path: &std::path::Path, progress: &Progress) -> anyhow::Result<Capture> {
    if !path.is_file() {
        return read_local(path, progress);
    }
    progress.stage.store(STAGE_PREPARING, Ordering::Relaxed);
    progress.check()?;
    let bytes = std::fs::read(path)?;
    progress.check()?;
    let g = orbiters_reconstruct::web::read_splat(&bytes)?;
    Ok(Capture::new(g, None, entry.view))
}

/// A session of this computer as the 3D view takes it: its splats less what was edited out, its sky, and the start view its upload would say.
pub fn read_local(dir: &std::path::Path, progress: &Progress) -> anyhow::Result<Capture> {
    use orbiters_core::reconstruction;
    progress.stage.store(STAGE_PREPARING, Ordering::Relaxed);
    // Its finished result, else the first picture of a run still sharpening it (batch 1231).
    let first = reconstruction::read_first(dir).is_some();
    let result = if first { reconstruction::first_dir(dir) } else { reconstruction::result_dir(dir) };
    progress.check()?;
    let (mut g, _, found) = orbiters_reconstruct::edit::read_for_view(&result.join(reconstruction::PLY_FILE))?;
    progress.check()?;
    // Edits of an earlier reconstruction are no edits of this one.
    if let orbiters_reconstruct::edit::Found::Current(edit) = &found {
        orbiters_reconstruct::edit::apply(&mut g, edit);
    }
    let sky_file = result.join(reconstruction::SKY_FILE);
    let sky = if sky_file.is_file() { Some(SkyMap::read(&sky_file)?) } else { None };
    let (views, start) = crate::views::recorded(dir)?;
    let (v, ground) = crate::views::eye_level(dir, &g, &views[start]);
    let depth = crate::views::depth_ahead(&g, &v);
    let target = [v.position[0] + v.forward[0] * depth, v.position[1] + v.forward[1] * depth, v.position[2] + v.forward[2] * depth];
    // The lamps put into it (Edit in 3D), once where it opens is known: that is the place's, not theirs.
    let mut sky = sky;
    if !first {
        orbiters_reconstruct::lights::apply(&result, &mut g);
        let lights = orbiters_reconstruct::lights::of_result(&result);
        sky = sky.map(|map| if lights.own_light() < 1.0 { lights.sky(&map) } else { map });
        progress.check()?;
    }
    let flip = |p: [f32; 3]| [p[0], p[1], -p[2]];
    let mut capture = Capture::new(g, sky, StartView { position: flip(v.position), target: flip(target), floor: Some(ground.floor), eye_height: Some(ground.eye_height) });
    capture.first = first;
    Ok(capture)
}

/// The listing, read on a thread of its own when asked (at most once a minute). Clones share it.
#[derive(Clone, Default)]
pub struct Catalog {
    state: Arc<Mutex<Listed>>,
}

impl Catalog {
    /// The one listing of this process: every panel of 3D worlds in it reads and refreshes the same, the sheet's and the headset's alike, so what one lists
    /// the other may show (verify3-r15: each had its own, and the headset refused a Show from the sheet until its own was read). In tests, one per test's
    /// thread, as tests run side by side.
    pub fn of_process() -> Catalog {
        #[cfg(not(test))]
        {
            static ONE: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
            ONE.get_or_init(Catalog::default).clone()
        }
        #[cfg(test)]
        {
            thread_local! {
                static ONE: Catalog = Catalog::default();
            }
            ONE.with(Catalog::clone)
        }
    }
}

#[derive(Default)]
struct Listed {
    entries: Vec<Entry>,
    /// Every world's feedback for everyone Orbiters gave (kept from the last answer when it fails).
    feedback: HashMap<String, Aggregate>,
    error: Option<String>,
    fetching: bool,
    fetched: Option<Instant>,
    /// Bumped with each new answer.
    version: u64,
}

/// Background feedback reads for 3D worlds (N20 / G43): transient 502/503/504/530/timeout/offline errors log at info
/// level while keeping cached feedback; non-passing errors or sustained outages (>=3 failures over >=2 min) warn once.
static WORLDS_FEEDBACK: crate::controller::streak::Quiet = crate::controller::streak::Quiet::new("3D worlds: worlds' feedback"); // i18n: not shown (the log)

fn handle_feedback_result(
    quiet: &crate::controller::streak::Quiet,
    now: Instant,
    result: anyhow::Result<HashMap<String, Aggregate>>,
) -> (Option<HashMap<String, Aggregate>>, bool) {
    match result {
        Ok(feedback) => {
            let recovered = quiet.answered_at(now);
            (Some(feedback), recovered)
        }
        Err(e) => {
            let warned = quiet.warns_at(
                now,
                crate::controller::streak::offline(&e),
                crate::controller::streak::passing(&e),
            );
            if warned {
                log_warn!("3D worlds: worlds' feedback: {e:#}", e = e);
            } else {
                log_info!("3D worlds: worlds' feedback: {e:#}", e = e);
            }
            (None, warned)
        }
    }
}

impl Catalog {
    /// Reads the listing again unless it was read lately or is being read.
    pub fn refresh(&self, source: &Source) {
        let mut s = self.state.locked();
        if s.fetching || s.fetched.is_some_and(|t| t.elapsed() < LISTING_FOR) {
            return;
        }
        s.fetching = true;
        let (state, source) = (self.state.clone(), source.clone());
        std::thread::Builder::new().name("3d-worlds-listing".into()).spawn(move || {
            let answer = source.listing();
            let (feedback, _) = handle_feedback_result(&WORLDS_FEEDBACK, Instant::now(), source.all_feedback());
            let mut s = state.locked();
            if let Some(feedback) = feedback {
                s.feedback = feedback;
            }
            s.fetching = false;
            s.version += 1;
            match answer {
                Ok(entries) => {
                    s.entries = entries;
                    s.error = None;
                    s.fetched = Some(Instant::now());
                }
                Err(e) => s.error = Some(format!("{e:#}")),
            }
        }).or_log("a thread could not be started");
    }

    /// The listing as if Orbiters had just answered `entries`.
    #[cfg(test)]
    pub fn put_for_test(&self, entries: Vec<Entry>) {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        s.entries = entries;
        s.fetched = Some(Instant::now());
        s.version += 1;
    }

    /// The listing's entry of this id now, if it lists one (its revision, who it is shared with), without copying the rest.
    pub fn entry(&self, id: u64) -> Option<Entry> {
        let s = self.state.locked();
        s.entries.iter().find(|e| e.id == id).cloned()
    }

    /// The entries, whether a read is under way, the last error, and the answer's number.
    pub fn snapshot(&self) -> (Vec<Entry>, bool, Option<String>, u64) {
        let s = self.state.locked();
        (s.entries.clone(), s.fetching, s.error.clone(), s.version)
    }

    /// Whether a read is under way, and the last error (without copying the entries).
    pub fn state(&self) -> (bool, Option<String>) {
        let s = self.state.locked();
        (s.fetching, s.error.clone())
    }

    /// A world's feedback for everyone as Orbiters last gave it: its capture's listing's, else the one of every world.
    pub fn feedback(&self, world_id: &str) -> Aggregate {
        let s = self.state.locked();
        let key = world_id.to_ascii_lowercase();
        s.entries
            .iter()
            .find(|e| e.world_id.eq_ignore_ascii_case(world_id))
            .map(|e| e.feedback.clone())
            .or_else(|| s.feedback.get(&key).cloned())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = r#"{"slots":1024,"previews":[
        {"slot":0,"key":2140057312,"id":7,"worldId":"wrld_home","name":"VRChat Home","author":"vrchat","uploader":"junowave",
         "splats":{"pc":1026271,"quest":513098,"coarse":42801},
         "view":{"position":[-0.148,1.469,-0.35],"target":[2.627,1.046,2.227],"floor":null,"eyeHeight":null},"sky":false,"official":false},
        {"slot":null,"key":5,"id":9,"worldId":"wrld_dawn","name":"Silent Dawn","author":"Mei","uploader":"someone",
         "splats":{},"view":{"position":[1,2,3],"target":[1,2,4],"floor":-4.33,"eyeHeight":1.66},"sky":true},
        {"slot":3,"key":6,"id":10,"worldId":"wrld_x","name":"No view","author":null,"uploader":null,"view":{"position":null,"target":null}}
    ],"feedback":{"WRLD_HOME":{"likes":41,"labels":{"mirror":9,"meetup":12,"pens":9,"gone":0},"comments":7,
        "recent":[{"by":"Kana","text":"The mirror room is perfect for photos.","at":"2026-10-29T21:04:00Z"},{"text":"no author"},{"by":"x"}]},
        "wrld_dawn":"not an object"}}"#;

    /// Enzo: "the 3D small view cut out the upper part too, show everything", and the floor is the world's. Nothing goes for its height, its size or for lying apart:
    /// none of this is haze (only floaters go, see `floaters`), not even a small opaque fragment alone in the air.
    #[test]
    fn a_small_capture_keeps_all_of_the_world() {
        let mut closed = scene(Some(2.8));
        // A tall thing, a large flat patch of floor, and a fragment on its own in the air.
        let mut g = closed.gaussians.clone();
        for i in 0..40 {
            splat(&mut g, 0.5, i as f32 * 0.5, 0.5);
        }
        g.push([1.0, 0.0, 1.0], [-0.2, -6.0, -0.2], [1.0, 0.0, 0.0, 0.0], 3.0, [0.5; 3]);
        splat(&mut g, 0.3, 9.0, 0.3);
        closed = Capture::new(g, None, closed.view);
        let small = closed.around_subject();
        assert_eq!(small.gaussians.len(), closed.gaussians.len(), "all of it");
        let top = small.gaussians.means.iter().map(|m| m[1]).fold(f32::MIN, f32::max);
        assert!(top >= 19.0, "up to its top: {top}");
        assert!(small.gaussians.means.iter().any(|m| m[1] <= 0.0), "and down to its floor");
    }

    /// What is first in its order is within the round whatever its height: what limits what shows at a zoom is how far across the ground it lies, and nothing else.
    #[test]
    fn what_shows_at_a_zoom_is_a_round_across_the_ground_and_has_no_height() {
        let closed = scene(Some(2.8));
        let small = closed.around_subject();
        let frame = closed.small_frame();
        let shown = &small.gaussians.means[..small.within(frame.reach)];
        assert!(shown.iter().all(|m| (m[0] - frame.middle[0]).hypot(m[2] - frame.middle[2]) <= frame.reach));
        assert!(shown.iter().any(|m| (m[1] - 2.8).abs() < 0.01), "a ceiling above it stays in the round");
        assert!(shown.iter().any(|m| m[1].abs() < 0.01), "and the floor under it");
    }

    fn splat(g: &mut Gaussians, x: f32, y: f32, z: f32) {
        g.push([x, y, z], [-3.5; 3], [1.0, 0.0, 0.0, 0.0], 3.0, [0.5; 3]);
    }

    /// A floor, far and wide, and on it near what the camera looks at a figure and some walls.
    fn scene(ceiling: Option<f32>) -> Capture {
        let mut g = Gaussians::default();
        for i in 0..400 {
            for j in 0..400 {
                splat(&mut g, -30.0 + i as f32 * 0.15, 0.0, -30.0 + j as f32 * 0.15);
            }
        }
        // Figure, 1.7 m tall, 2 m from the target.
        for i in 0..6000 {
            let t = i as f32 / 6000.0;
            splat(&mut g, 2.0 + (t * 90.0).sin() * 0.2, t * 1.7, 0.3 + (t * 70.0).cos() * 0.2);
        }
        // Walls around, 2.6 m high.
        for i in 0..20000 {
            let t = i as f32 / 20000.0;
            let a = t * std::f32::consts::TAU;
            splat(&mut g, a.cos() * 3.2, (t * 300.0).fract() * 2.6, a.sin() * 3.2);
        }
        if let Some(y) = ceiling {
            for i in 0..200 {
                for j in 0..200 {
                    splat(&mut g, -3.2 + i as f32 * 0.032, y, -3.2 + j as f32 * 0.032);
                }
            }
        }
        let view = StartView { position: [0.0, 1.6, 4.0], target: [0.0, 1.0, 0.0], floor: Some(0.0), eye_height: None };
        Capture::new(g, None, view)
    }

    /// Round 3's judges: "a flat disc of ground". What it shows is chosen from what stands in the capture.
    #[test]
    fn a_small_capture_is_framed_on_what_stands_up_in_it() {
        let open = scene(None);
        let frame = open.small_frame();
        assert!(frame.reach >= 2.2 && frame.reach <= 7.0, "the room's width, not the whole floor: {frame:?}");
        assert!(frame.middle[1] > 0.3, "its middle is above the ground: {frame:?}");
        let closed = scene(Some(2.8));
        let frame = closed.small_frame();
        let small = closed.around_subject();
        assert!(small.within(frame.reach) > 300, "{frame:?}");
        // And it holds the figure, not a plate of floor beside it.
        assert!(frame.reach > 2.0, "{frame:?}");
        // In order across the ground from its middle, and its view looks the way the capture's did.
        assert!(small.distances.windows(2).all(|w| w[0] <= w[1]));
        assert!((small.view.yaw() - closed.view.yaw()).abs() < 1e-4);
        assert_eq!(small.small_reach(), frame.reach);
        assert_eq!(small.view.ground(), frame.ground);
    }

    #[test]
    fn the_listing_keeps_entries_with_a_start_view() {
        let entries = parse(LISTING).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].slot, Some(0));
        assert_eq!(entries[0].key, 2140057312);
        assert_eq!(entries[0].splats, 1026271);
        assert_eq!(entries[0].view.floor, None);
        assert_eq!(entries[1].slot, None);
        assert_eq!(entries[1].view.floor, Some(-4.33));
        assert_eq!(entries[1].view.eye_height, Some(1.66));
        assert!(entries[1].sky);
    }

    #[test]
    fn the_listing_gives_each_world_its_numbers_and_feedback() {
        let entries = parse(LISTING).unwrap();
        let home = &entries[0].feedback;
        assert_eq!((home.likes, home.comments), (41, 7));
        assert_eq!(home.labels, [("meetup".to_string(), 12), ("mirror".to_string(), 9), ("pens".to_string(), 9)], "highest first, then the list's order");
        assert_eq!(home.label("mirror"), 9);
        assert_eq!(home.recent.len(), 2, "a comment without its text is left out");
        assert_eq!(home.recent[1].0, "");
        assert_eq!(entries[1].feedback, Aggregate::default(), "feedback shaped otherwise: none, the listing still read");
        let json = r#"{"previews":[{"slot":1,"key":1,"id":1,"worldId":"wrld_a","name":"A","author":null,"uploader":null,
            "view":{"position":[0,1,0],"target":[0,1,1]},"capturedAt":"2026-10-12T20:00:00Z","capacity":32,"visits":12345.0,"favorites":-1,
            "pictures":4,"shared":true,"for":["Mei"," Kana "]}]}"#;
        let a = &parse(json).unwrap()[0];
        assert_eq!((a.capacity, a.visits, a.favorites, a.pictures), (Some(32), Some(12345), None, 4));
        assert_eq!(a.captured_at.as_deref(), Some("2026-10-12T20:00:00Z"));
        assert!(a.for_player(Some("kana")) && a.for_player(Some("Mei")));
        assert!(!a.for_player(Some("someone")) && !a.for_player(None), "shared with others: not listed for this player");
        assert!(entries[0].for_player(None), "public: everyone");
    }

    #[test]
    fn search_looks_in_the_world_its_author_and_the_sharer() {
        let entries = parse(LISTING).unwrap();
        let find = |q: &str| entries.iter().filter(|e| e.matches(q)).map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(find(""), vec![7, 9]);
        assert_eq!(find("home"), vec![7]);
        assert_eq!(find("MEI"), vec![9]);
        assert_eq!(find("junowave"), vec![7]);
        assert_eq!(find("  dawn "), vec![9]);
        assert!(find("nothing like it").is_empty());
    }

    /// A world or a sharer whose name is decorated (full-width, spaced letters) is found by its plain letters; the
    /// name and the author are not run together.
    #[test]
    fn search_finds_decorated_names() {
        let e = Entry::local("C:/c/1".into(), "\u{FF2D}\u{FF49}\u{FF44}\u{FF4E}\u{FF49}\u{FF47}\u{FF48}\u{FF54} \u{2606} Roof".into(), 1);
        assert!(e.matches("midnight roof") && e.matches("MIDNIGHT") && e.matches("roof"));
        let entries = parse(LISTING).unwrap();
        let find = |q: &str| entries.iter().filter(|e| e.matches(q)).map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(find("\u{FF2D}\u{FF25}\u{FF29}"), vec![9], "typed in full-width, found in plain letters");
        assert_eq!(find("m e i"), vec![9]);
    }

    #[test]
    fn a_tree_gives_its_leaf_boxes_splats() {
        use orbiters_reconstruct::tree::{Node, Tree};
        // A root with one merged splat and two leaves of two and one.
        let mut splats = Gaussians::default();
        for x in [9.0f32, 1.0, 2.0, 3.0] {
            splats.push([x, 0.0, 0.0], [0.1f32.ln(); 3], [1.0, 0.0, 0.0, 0.0], 3.0, [200.0 / 255.0, 100.0 / 255.0, 50.0 / 255.0]);
        }
        let node = |error: f32, parent: Option<u32>, start: u32, count: u32| Node {
            center: [2.0, 0.0, 0.0],
            radius: 9.0,
            error,
            parent,
            depth: u32::from(parent.is_some()),
            start,
            count,
            leaf: error == 0.0,
        };
        let tree = Tree { nodes: vec![node(0.5, None, 0, 1), node(0.0, Some(0), 1, 2), node(0.0, Some(0), 3, 1)], splats };
        let file = tree.file(77, 0);
        let g = tree_leaves(&file, 77).unwrap();
        let xs: Vec<f32> = g.means.iter().map(|m| m[0]).collect();
        assert!(xs.len() == 3 && xs.iter().zip([1.0, 2.0, 3.0]).all(|(a, b)| (a - b).abs() < 1e-4), "the merged root splat is left out: {xs:?}");
        assert!(tree_leaves(&file, 78).unwrap_err().to_string().contains("replaced"));
        assert!(tree_leaves(&file[..100], 77).is_err());
        let mut v1 = file.clone();
        v1[8] = 1;
        assert!(tree_leaves(&v1, 77).unwrap_err().to_string().contains("share the capture again"), "no reader of version 1");
    }

    #[test]
    fn a_capture_is_ordered_outward_from_its_start_eye() {
        let mut g = Gaussians::default();
        for x in [5.0f32, -1.0, 3.0, 0.5] {
            g.push([x, 1.6, 0.0], [-2.0; 3], [1.0, 0.0, 0.0, 0.0], 0.0, [0.5; 3]);
        }
        let view = StartView { position: [0.0, 1.6, 0.0], target: [0.0, 1.6, -1.0], floor: None, eye_height: None };
        let c = Capture::new(g, None, view);
        assert_eq!(c.gaussians.means.iter().map(|m| m[0]).collect::<Vec<_>>(), vec![0.5, -1.0, 3.0, 5.0]);
        assert_eq!(c.within(1.0), 2);
        assert_eq!(c.within(100.0), 4);
        assert_eq!(c.farthest(), 5.0);
    }

    /// N20 (G43): `all_feedback()` preserves HTTP status in `Answered` so `streak::passing` recognizes transient
    /// 502/503/504/530/timeout/offline failures and keeps cached feedback without warning, while non-passing errors
    /// (4xx/500/parse) warn once and sustained outages (>=3 failures over >=2 min) warn once and recover cleanly.
    #[test]
    fn worlds_feedback_filters_transient_errors_and_warns_on_non_passing_or_sustained_outages() {
        use crate::controller::streak::{self, Quiet, LIVE_SAID_AFTER};
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let status_err = |status| answered(Answered { url: None, status });

        // Status preservation through `answered(Answered { .. })`.
        assert!(streak::passing(&status_err(502)));
        assert!(streak::passing(&status_err(503)));
        assert!(streak::passing(&status_err(504)));
        assert!(streak::passing(&status_err(530)));
        assert!(!streak::passing(&status_err(500)));
        assert!(!streak::passing(&status_err(403)));
        assert!(!streak::passing(&status_err(404)));

        // Single transient 503, 530, timeout, and offline DNS do not warn and keep cached feedback.
        let q = Quiet::isolated("3D worlds: worlds' feedback");
        let cached = HashMap::from([("wrld_a".to_string(), Aggregate { likes: 5, ..Default::default() })]);
        let mut stored = cached.clone();
        for (i, err) in [
            status_err(503),
            status_err(530),
            ureq::Error::Timeout(ureq::Timeout::Global).into(),
            ureq::Error::HostNotFound.into(),
        ]
        .into_iter()
        .enumerate()
        {
            let (got, warned) = handle_feedback_result(&q, at(i as u64 * 10), Err(err));
            assert!(!warned, "transient failure #{i} must not warn");
            assert!(got.is_none());
            if let Some(fresh) = got {
                stored = fresh;
            }
            assert_eq!(stored, cached, "cached feedback preserved on failure");
        }

        // Non-passing 500 and parse errors warn immediately once per streak.
        let q_err = Quiet::isolated("3D worlds: worlds' feedback");
        let (got, warned) = handle_feedback_result(&q_err, at(0), Err(status_err(500)));
        assert!(got.is_none() && warned, "HTTP 500 must warn immediately");
        let (_, warned_again) = handle_feedback_result(&q_err, at(10), Err(status_err(500)));
        assert!(!warned_again, "second 500 in same streak stays quiet");
        let q_parse = Quiet::isolated("3D worlds: worlds' feedback");
        let (_, warned_parse) = handle_feedback_result(&q_parse, at(0), Err(parse_feedback("not json").unwrap_err()));
        assert!(warned_parse, "parse error must warn immediately");

        // Sustained outage (>=3 failures spanning >=2 min) warns once, then logs recovery on success.
        let q_outage = Quiet::isolated("3D worlds: worlds' feedback");
        assert!(!handle_feedback_result(&q_outage, at(0), Err(status_err(503))).1);
        assert!(!handle_feedback_result(&q_outage, at(60), Err(status_err(530))).1);
        assert!(handle_feedback_result(&q_outage, at(LIVE_SAID_AFTER.as_secs()), Err(status_err(503))).1, "3rd failure at >=2 min warns once");
        assert!(!handle_feedback_result(&q_outage, at(LIVE_SAID_AFTER.as_secs() + 30), Err(status_err(503))).1, "already warned in streak");
        let (fresh, recovered) = handle_feedback_result(&q_outage, at(LIVE_SAID_AFTER.as_secs() + 60), Ok(cached.clone()));
        assert_eq!(fresh, Some(cached));
        assert!(recovered, "recovery logged once streak ends");
    }

    /// A world whose line is cut on the way goes on where it was, and is kept as the version it is: asked for again, the
    /// storage sends nothing.
    #[test]
    fn a_world_cut_on_the_way_goes_on_where_it_was() {
        use std::io::{BufRead as _, BufReader, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let answers = [
                "200 OK\r\nETag: \"v1\"\r\nContent-Length: 10\r\n\r\n0123",
                "206 Partial Content\r\nETag: \"v1\"\r\nContent-Range: bytes 4-9/10\r\nContent-Length: 6\r\n\r\n456789",
                "304 Not Modified\r\nETag: \"v1\"\r\n\r\n",
            ];
            answers.map(|answer| {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty());
                let said: Vec<String> = lines.map(|l| l.to_ascii_lowercase()).filter(|l| l.starts_with("range:") || l.starts_with("if-")).collect();
                write!(stream, "HTTP/1.1 {}", answer.replacen("\r\n", "\r\nConnection: close\r\n", 1)).unwrap();
                said.join(" ")
            })
        });
        let dir = std::env::temp_dir().join(format!("orbiters-world-cut-{}", std::process::id()));
        let source = Source { api: Api::at(&base), files: None, disk: Some(Arc::new(Disk::new(dir.clone(), 1 << 20, 0))), server: None };
        for _ in 0..2 {
            let progress = Progress::default();
            assert_eq!(source.fetch_kept(&format!("{base}world"), "a", &progress).unwrap(), b"0123456789");
            assert_eq!((progress.read.load(Ordering::Relaxed), progress.total.load(Ordering::Relaxed)), (10, 10));
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(asked.join().unwrap(), ["", "range: bytes=4- if-range: \"v1\"", "if-none-match: \"v1\""]);
    }
}
