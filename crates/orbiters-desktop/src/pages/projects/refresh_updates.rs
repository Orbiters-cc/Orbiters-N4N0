//! Local inventory, public offers and VPM resolution advance independently. A slow
//! gallery request must never hold the scan, a cached offer, or another asset's result.
use super::gallery_card::Look;
use crate::pages::{cache_root, frame_in, Job};
use orbiters_core::account::Server;
use orbiters_projects::{
    discovery,
    gallery_updates::{self, Carried, Offer},
    updates,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) const EVERY: Duration = Duration::from_secs(15);
const LOCAL: Duration = Duration::from_secs(10);
const CONCURRENT: usize = 3;

#[derive(Default, PartialEq, Clone)]
struct Installed {
    assets: Vec<Carried>,
    in_place: bool,
    package_stamp: u64,
}
type Inventory = HashMap<PathBuf, Installed>;
type Offers = HashMap<u64, Offer>;
type Cards = (HashMap<PathBuf, Look>, HashSet<PathBuf>, HashSet<PathBuf>);

fn file(server: Server, id: u64) -> PathBuf {
    cache_root().join("gallery-offers").join(server.cache_name()).join(format!("{id}.json"))
}

fn inventory(projects: discovery::Projects, server: Server) -> (Inventory, Offers) {
    let dir = orbiters_core::paths::avatars_dir();
    let mut local = Inventory::new();
    let mut cached = Offers::new();
    for p in projects.iter().filter(|p| p.registered && !p.missing) {
        let path = &p.path;
        let assets = gallery_updates::carried(&dir, path, &p.avatars, server.n4n0_gallery_asset_id());
        for item in &assets {
            let id = item.asset_id;
            if let Some(offer) = std::fs::read(file(server, id)).ok().and_then(|b| serde_json::from_slice::<Offer>(&b).ok()).filter(|o| o.asset_id == id) {
                cached.insert(id, offer);
            }
        }
        local.insert(
            path.clone(),
            Installed {
                assets,
                in_place: gallery_updates::my_avatar_updates_in_place(path),
                package_stamp: discovery::fingerprint(&path.join("Packages/vpm-manifest.json")),
            },
        );
    }
    (local, cached)
}

async fn resolve(local: Inventory, offers: Offers, prerelease: bool) -> Cards {
    let mut cards = Cards::default();
    let cached = updates::Cached::read(&orbiters_projects::vcc_dir()).await.ok();
    for (path, installed) in local {
        let project = match &cached {
            Some(c) if installed.package_stamp != 0 => c.project(&path).await.ok(),
            _ => None,
        };
        let mut updates = Vec::new();
        for update in gallery_updates::updates(&installed.assets, &offers) {
            let needs = &offers[&update.carried.asset_id].dependencies;
            if needs.is_empty()
                || match &project {
                    Some(p) => p.fits(needs).await,
                    None => false,
                }
            {
                updates.push(update);
            }
        }
        if let Some(p) = project {
            let (any, batch) = p.update_flags(prerelease).await;
            if any {
                cards.1.insert(path.clone());
            }
            if batch {
                cards.2.insert(path.clone());
            }
        }
        cards.0.insert(path.clone(), Look { path, updates, in_place: installed.in_place });
    }
    cards
}

#[derive(Default)]
pub(super) struct Refresh {
    server: Option<Server>,
    visit: Option<u64>,
    scanned: Option<discovery::Projects>,
    read_at: Option<Instant>,
    reading: Job<(Inventory, Offers)>,
    installed: Inventory,
    offers: Offers,
    asked: HashMap<u64, Instant>,
    requests: HashMap<u64, Job<Result<Option<Offer>, ()>>>,
    dirty: bool,
    prerelease: bool,
    solving: Job<Cards>,
    packages: HashSet<PathBuf>,
    batch_packages: HashSet<PathBuf>,
}

impl Refresh {
    pub(super) fn visiting(&self, visit: u64) -> bool {
        self.visit != Some(visit)
    }

    pub(super) fn invalidate(&mut self) {
        self.read_at = None;
        self.asked.clear();
        self.dirty = true;
    }

    pub(super) fn listings_changed(&mut self) {
        self.dirty = true;
    }

    pub(super) fn checking(&self) -> bool {
        !self.requests.is_empty() || self.solving.running()
    }

    pub(super) fn packages(&self, path: &Path) -> bool {
        self.packages.contains(path)
    }

    pub(super) fn batch_packages(&self, path: &Path) -> bool {
        self.batch_packages.contains(path)
    }

    pub(super) fn set_fixture_packages(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.packages = paths.into_iter().collect();
        self.batch_packages = self.packages.clone();
    }

    pub(super) fn poll(
        &mut self,
        ctx: &egui::Context,
        projects: &discovery::Projects,
        server: Server,
        visit: u64,
        prerelease: bool,
        looks: &mut HashMap<PathBuf, Look>,
    ) {
        if self.server != Some(server) {
            *self = Self { server: Some(server), ..Default::default() };
            looks.clear();
        }
        if self.visit.replace(visit) != Some(visit) {
            self.read_at = None;
            self.asked.retain(|_, t| t.elapsed() < Duration::from_secs(3));
        }
        if let Some((local, cached)) = self.reading.take() {
            for (id, offer) in cached {
                if !self.asked.contains_key(&id) {
                    self.offers.entry(id).or_insert(offer);
                }
            }
            if local.is_empty() {
                looks.clear();
                self.packages.clear();
                self.batch_packages.clear();
            }
            if self.installed != local {
                self.installed = local;
                self.dirty = true;
            }
        }
        // Progressive discovery also emits scans for status changes. Only changed
        // project/scene inputs need another read, regardless of filter or scroll position.
        let changed = self.scanned.as_ref().is_none_or(|old| {
            fn keys(p: &discovery::Project) -> (&Path, &[orbiters_projects::avatars::Avatar]) {
                (&p.path, &p.avatars)
            }
            if std::ptr::eq(old.as_slice(), projects.as_slice()) {
                return false;
            }
            let listed = |p: &&discovery::Project| p.registered && !p.missing;
            !old.iter().filter(listed).map(keys).eq(projects.iter().filter(listed).map(keys))
        });
        let live = orbiters_ui::anim::is_live(ctx);
        if live && !self.reading.running() && (changed || self.read_at.is_none_or(|t| t.elapsed() >= LOCAL)) {
            self.scanned = Some(projects.clone());
            self.read_at = Some(Instant::now());
            let projects = projects.clone();
            self.reading = Job::spawn(ctx, move || inventory(projects, server));
        }
        if live {
            if let Some(at) = self.read_at {
                frame_in(ctx, LOCAL.saturating_sub(at.elapsed()).as_secs_f64());
            }
        }
        self.requests.retain(|id, job| {
            match job.take() {
                Some(Ok(answer)) => {
                    if self.offers.get(id) != answer.as_ref() {
                        self.dirty = true;
                        if let Some(offer) = answer {
                            self.offers.insert(*id, offer);
                        } else {
                            self.offers.remove(id);
                        }
                    }
                }
                Some(Err(())) => {} // A failed request keeps this asset's previous answer.
                None => return job.running(),
            }
            false
        });
        if live {
            let ids: BTreeSet<_> = self.installed.values().flat_map(|p| p.assets.iter().map(|a| a.asset_id)).collect();
            let nano = server.n4n0_gallery_asset_id().filter(|id| ids.contains(id));
            for id in nano.into_iter().chain(ids.into_iter().filter(|id| Some(*id) != nano)) {
                if let Some(at) = self.asked.get(&id) {
                    let left = EVERY.saturating_sub(at.elapsed());
                    if !left.is_zero() {
                        frame_in(ctx, left.as_secs_f64());
                        continue;
                    }
                }
                if self.requests.len() >= CONCURRENT || self.requests.contains_key(&id) {
                    continue;
                }
                self.asked.insert(id, Instant::now());
                let previous = self.offers.get(&id).cloned();
                self.requests.insert(
                    id,
                    Job::spawn(ctx, move || {
                        let offer = gallery_updates::offer(server.api(), id).map_err(|_| ())?;
                        if offer == previous {
                            return Ok(offer);
                        }
                        let path = file(server, id);
                        if let Some(value) = &offer {
                            let _ = orbiters_projects::write_json(&path, value);
                        } else {
                            let _ = std::fs::remove_file(path);
                        }
                        Ok(offer)
                    }),
                );
            }
        }
        if let Some((assets, packages, batch_packages)) = self.solving.take() {
            if !self.installed.is_empty() {
                *looks = assets;
                self.packages = packages;
                self.batch_packages = batch_packages;
            }
        }
        if self.prerelease != prerelease {
            self.prerelease = prerelease;
            self.dirty = true;
        }
        if self.dirty && !self.solving.running() && !self.installed.is_empty() {
            self.dirty = false;
            let (local, offers) = (self.installed.clone(), self.offers.clone());
            self.solving = Job::spawn(ctx, move || orbiters_projects::runtime().map(|rt| rt.block_on(resolve(local, offers, prerelease))).unwrap_or_default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_projects::avatars::Avatar;

    #[test]
    fn cached_card_works_while_the_response_is_pending_and_a_new_project_joins() {
        let temp = cache_root().join("project-refresh-test");
        let server = Server::Development;
        let id = 918273645;
        let first = discovery::Project { registered: true, path: temp.join("first"), ..Default::default() };
        let second = discovery::Project {
            registered: true,
            path: temp.join("second"),
            avatars: vec![Avatar { id: "avtr_u4".into(), name: "Fox".into(), scene: "Assets/Fox.unity".into(), ..Default::default() }],
            ..Default::default()
        };
        let dir = orbiters_core::paths::avatars_dir();
        let manifest = dir.join("avtr_u4.json");
        orbiters_projects::write_json(
            &manifest,
            &serde_json::json!({"format": "orbiters.avatar", "avatar_id": "avtr_u4",
            "project":second.path, "gallery":[{"asset_id":id, "name":"Hood", "version":"1.0.0"}]}),
        )
        .unwrap();
        let offer = Offer { asset_id: id, latest: "1.1.0".into(), ..Default::default() };
        orbiters_projects::write_json(&file(server, id), &offer).unwrap();
        assert_ne!(file(server, id), file(Server::Production, id));
        let ctx = egui::Context::default();
        let mut refresh = Refresh { server: Some(server), ..Default::default() };
        let mut looks = HashMap::new();
        let projects = vec![first.clone()].into();
        refresh.poll(&ctx, &projects, server, 1, false, &mut looks);
        let (send, receive) = std::sync::mpsc::channel();
        refresh.requests.insert(id, Job::spawn(&ctx, move || receive.recv().unwrap()));
        let projects = vec![first, second.clone()].into();
        let start = Instant::now();
        loop {
            refresh.poll(&ctx, &projects, server, 1, false, &mut looks);
            if looks.get(&second.path).is_some_and(|l| !l.updates.is_empty()) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8), "the new card cannot wait for the pending response");
            std::thread::yield_now();
        }
        assert_eq!(looks[&second.path].updates[0].latest, "1.1.0");
        refresh.asked.insert(id, Instant::now());
        send.send(Ok(Some(Offer { latest: "1.2.0".into(), ..offer }))).unwrap();
        let start = Instant::now();
        loop {
            refresh.poll(&ctx, &projects, server, 1, false, &mut looks);
            if looks[&second.path].updates[0].latest == "1.2.0" {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8), "the card and panel should see the new version without reopening");
            std::thread::yield_now();
        }
        std::fs::remove_file(manifest).unwrap();
        std::fs::remove_file(file(server, id)).unwrap();
    }
}
