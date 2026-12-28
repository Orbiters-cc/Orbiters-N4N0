//! The sharp pictures of the other computers' projects. A card shows the small one of the catalogue at once; while it is on screen
//! this looks for its sharp one among those kept (on a worker), asks the service for those that are not, and puts each in the place
//! of the small one, with the same frame and nothing in between. Without one (an older N4N0 there) the small one stays.
use super::*;
use orbiters_project_sync::pictures::{self, Id};

/// How many stay ready to draw; the ones seen longest ago go first.
const READY: usize = 32;
/// Read at once.
const TOGETHER: usize = 6;
/// Asked for again this often while one on screen is missing, in seconds.
const AGAIN: f64 = 20.0;
/// While the page is scrolled, asked for this often at most.
const SCROLLED: f64 = 0.5;

#[derive(Default)]
pub(super) struct Sharp {
    /// The names of the small ones' sharp ones.
    pub names: HashMap<u64, Id>,
    ready: HashMap<u64, (TextureHandle, u64)>,
    /// On screen since the last look.
    seen: Vec<u64>,
    frame: u64,
    /// Looked for and not kept, as long as nothing came.
    missing: HashSet<u64>,
    came: u64,
    job: Job<Vec<(u64, Option<ColorImage>)>>,
    asked: Option<(Vec<Id>, f64)>,
}

impl Sharp {
    pub fn is_empty(&self) -> bool {
        self.ready.is_empty()
    }
    pub fn let_go(&mut self) {
        self.ready = HashMap::new();
    }
    /// The one to draw now, and that it is wanted.
    pub fn picture(&mut self, cover: u64) -> Option<TextureHandle> {
        if !self.seen.contains(&cover) {
            self.seen.push(cover);
        }
        let (texture, seen) = self.ready.get_mut(&cover)?;
        *seen = self.frame;
        Some(texture.clone())
    }
    fn took(&mut self, ctx: &egui::Context, read: Vec<(u64, Option<ColorImage>)>) {
        for (cover, image) in read {
            let Some(image) = image else {
                self.missing.insert(cover);
                continue;
            };
            self.ready.insert(cover, (ctx.load_texture("project-elsewhere-sharp", image, egui::TextureOptions::LINEAR), self.frame));
        }
        while self.ready.len() > READY {
            let Some(oldest) = self.ready.iter().min_by_key(|(_, (_, seen))| *seen).map(|(k, _)| *k) else { break };
            self.ready.remove(&oldest);
        }
    }
    /// Once a frame, before the page draws. `came`: how many came to this computer so far.
    pub fn poll(&mut self, ctx: &egui::Context, cx: &Cx, fixture: bool, rows: &Snapshot) {
        self.frame += 1;
        let came = cx.snap.devices.project_pictures;
        if std::mem::replace(&mut self.came, came) != came {
            self.missing.clear();
        }
        if let Some(read) = self.job.take() {
            self.took(ctx, read);
        }
        let seen = std::mem::take(&mut self.seen);
        let names = &self.names;
        self.missing.retain(|c| names.contains_key(c));
        self.ready.retain(|c, _| names.contains_key(c));
        let look: Vec<(u64, Id)> = seen
            .iter()
            .filter(|c| !self.ready.contains_key(c) && !self.missing.contains(c))
            .filter_map(|c| Some((*c, *names.get(c)?)))
            .take(TOGETHER)
            .collect();
        if !look.is_empty() && !self.job.running() {
            if fixture {
                let read = look.into_iter().map(|(c, name)| (c, super::fixtures::sharp(&name))).collect();
                self.took(ctx, read);
            } else {
                self.job = Job::spawn(ctx, move || {
                    let mut found: HashMap<Id, ColorImage> = pictures::load(&pictures::folder(), &look.iter().map(|l| l.1).collect::<Vec<_>>())
                        .into_iter()
                        .map(|(name, p)| (name, ColorImage::from_rgb([p.width() as usize, p.height() as usize], p.as_raw())))
                        .collect();
                    look.into_iter().map(|(c, name)| (c, found.remove(&name))).collect()
                });
            }
        }
        // Asked for by the service: of a computer that is on, and never while a game runs here.
        let missing: Vec<u64> = seen.into_iter().filter(|c| self.missing.contains(c)).collect();
        if missing.is_empty() || cx.snap.vrchat.running {
            return;
        }
        let there: HashSet<u64> = rows.projects.iter().filter(|r| r.online && !r.cover_jpeg.is_empty()).map(|r| hash(&r.cover_jpeg)).collect();
        let wanted: Vec<Id> = missing.iter().filter(|c| there.contains(c)).filter_map(|c| self.names.get(c).copied()).collect();
        if wanted.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let wait = match &self.asked {
            Some((before, at)) => at + if *before == wanted { AGAIN } else { SCROLLED } - now,
            None => 0.0,
        };
        if wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        self.asked = Some((wanted.clone(), now));
        #[cfg(test)]
        super::tests::WANTED.with(|s| s.borrow_mut().push(wanted.clone()));
        cx.ctl.devices(crate::devices::Command { generation: cx.snap.devices.generation, action: crate::devices::Action::ProjectPictures(wanted) });
    }
}
