//! The 3D pictures around the person while VRChat starts (the owner, batch 1308: "a bunch of already in cache 3D pictures show one after the
//! other with cool transitions"), under [`crate::overlay::launching`]. They are the light copies of pictures already on this computer
//! ([`super::light`]); nothing is downloaded.
//!
//! It begins as a night with points of light, there as soon as the graphics card is ready, and the first picture grows out of it. One gives way
//! to the next behind a wave of light that runs outward from the person's feet ([`orbiters_reconstruct::change_gpu`]): the floor and the
//! horizon stay where they are, and nothing turns around the person. With one picture it comes and goes with the night; with none, waves cross
//! the night. With reduced motion there is no wave: a picture stays, fades to dark, and the next one comes.
//!
//! It is drawn far away ([`FAR_M`]), behind everything of ours, by a renderer of its own that goes with it, device and all.

use crate::controller::streak::{any_or_log_unless_passing, Rounds};
use orbiters_core::app_log::OrLog as _;
use super::cache::Disk;
use super::catalog::Capture;
use super::light::{self, Light, Lights, SKY};
use super::view::View;
use orbiters_openvr as vr;
use orbiters_reconstruct::gaussians::Gaussians;
use orbiters_reconstruct::sky::SkyMap;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Half the pictures' cube: whatever of ours stands within arm's reach or a few steps is in front of it.
pub const FAR_M: f32 = 8.0;
/// A picture stays this long once it is whole.
const STAYS: Duration = Duration::from_millis(5000);

/// The light copies follow the list, on a thread of its own: it alone says which pictures everyone may see, so it is read once where there are
/// copies (one whose picture is no longer for everyone goes) or pictures kept from before there were any. With neither, nothing is read.
pub fn light_copies_from_before() {
    std::thread::Builder::new().name("3d-worlds-lights-due".into()).spawn(|| {
        let source = super::catalog::Source::current();
        if source.light_copies_wait() {
            any_or_log_unless_passing(source.listing(), "the list for the light copies was not read"); // i18n: not shown (the log)
        }
    }).or_log("a thread could not be started");
}

/// The light copies for the next start, made before SteamVR starts: in the service, once in each of its runs, while neither a game nor SteamVR runs
/// (`busy`; none: the service ends), with the lowest wish for the processor. A start may be the first thing its person does, so where no picture was ever
/// seen a few are fetched (`may_fetch`: not over a line that is paid by what comes).
pub fn light_copies_before_vr(busy: impl Fn() -> Option<bool> + Send + 'static, may_fetch: impl Fn() -> bool + Send + 'static) {
    /// After the app's own start; between two looks; and after a round that did not get there.
    const FIRST: Duration = Duration::from_secs(15);
    const LOOK: Duration = Duration::from_secs(5);
    const AGAIN: Duration = Duration::from_secs(600);
    const ROUNDS: u32 = 12;
    std::thread::Builder::new().name("3d-worlds-lights-early".into()).spawn(move || {
        orbiters_projects::discovery::low_priority();
        std::thread::sleep(FIRST);
        let mut calm = 0;
        let mut rounds = Rounds { away: 0, said_at: ROUNDS };
        for _round in 0..ROUNDS {
            // Quiet twice in a row: not between a game's end and the next one's start.
            while calm < 2 {
                match busy() {
                    None => return,
                    Some(true) => calm = 0,
                    Some(false) => calm += 1,
                }
                std::thread::sleep(LOOK);
            }
            let made = super::catalog::Source::current().light_copies_made(may_fetch(), &|| busy() != Some(false));
            if let Ok(true) = made {
                return;
            }
            // (Orbiters away for a moment is no fault: they are tried again, 60346, 60350. Away in every round, it is said once.)
            if rounds.says(&made) {
                made.or_log("the light copies were not made");
            } else if let Err(e) = made {
                orbiters_core::log_info!("the light copies were not made: {e:#}", e = e); // i18n: not shown (the log)
            }
            calm = 0;
            std::thread::sleep(AGAIN);
        }
    }).or_log("a thread could not be started");
}

/// The order: the least lately shown first ([`Lights::names`]), so that two starts never begin alike.
struct Order {
    names: Vec<String>,
    at: usize,
}

/// What comes next.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Next {
    Picture(String),
    Night,
}

impl Order {
    /// After `night`: whether the night is what shows now.
    fn next(&mut self, night: bool) -> Next {
        match self.names.len() {
            0 => Next::Night,
            // One alone comes and goes with the night.
            1 if !night => Next::Night,
            n => {
                self.at += 1;
                Next::Picture(self.names[(self.at - 1) % n].clone())
            }
        }
    }

    fn forget(&mut self, name: &str) {
        self.names.retain(|n| n != name);
    }
}

/// A night with points of light around the origin, near ones slow to pass and far ones as stars; `seed` tells two nights apart.
pub fn night(seed: u64) -> Light {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut own = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut g = Gaussians::default();
    for i in 0..2200 {
        let near = i < 260;
        let round = own() * std::f32::consts::TAU;
        // More of them low, where a horizon is.
        let up = own().powi(2) * 1.45 + 0.02;
        let far = if near { 3.0 + own() * 9.0 } else { 30.0 + own() * 40.0 };
        let at = [round.sin() * up.cos() * far, 0.35 + up.sin() * far, round.cos() * up.cos() * far];
        let size = if near { 0.004 + own() * 0.006 } else { far * (0.0006 + own().powi(3) * 0.0016) };
        let warm = own();
        let bright = 0.45 + own() * 0.55;
        g.push(at, [size.ln(); 3], [1.0, 0.0, 0.0, 0.0], if near { 0.2 } else { 2.0 }, [bright * (0.72 + 0.28 * warm), bright * 0.86, bright * (1.0 - 0.2 * warm)]);
    }
    let mut rgb = Vec::with_capacity(SKY * SKY / 2);
    for y in 0..SKY / 2 {
        // A breath of light at the horizon, near black above and under.
        let away = ((y as f32 + 0.5) / (SKY / 2) as f32 - 0.5).abs() * 2.0;
        let glow = (-away * 7.0).exp();
        rgb.extend(std::iter::repeat_n([0.012 + 0.045 * glow, 0.016 + 0.06 * glow, 0.035 + 0.11 * glow], SKY));
    }
    Light { world: String::new(), who: light::Who::default(), gaussians: g, sky: Some(SkyMap { width: SKY as u32, rgb }) }
}

/// What a thread got ready: the next picture, and it in one set with the one before it.
pub struct Ready {
    pub light: Arc<Light>,
    pub both: Arc<Capture>,
}

/// The pictures one after the other, each read and put in one set with the one before it on a thread of its own: for the headset's show and for the
/// window's.
pub struct Queue {
    order: Order,
    /// The one that shows.
    now: Arc<Light>,
    coming: Option<Receiver<Result<Ready, String>>>,
    ready: Option<Ready>,
    /// Reduced motion: each alone, with nothing to become.
    calm: bool,
    disk: Arc<Disk>,
    nights: u64,
    /// It counts as showing ([`light::SHOWING`]): no copies are made beside it.
    counts: bool,
}

impl Queue {
    pub fn begin(calm: bool) -> Self {
        Self::of(calm, Arc::new(Disk::in_cache()))
    }

    fn of(calm: bool, disk: Arc<Disk>) -> Self {
        let names = Lights(&disk).names();
        let mut queue = Self { order: Order { names, at: 0 }, now: Arc::new(night(1)), coming: None, ready: None, calm, disk, nights: 1, counts: false };
        queue.get_next();
        queue
    }

    /// It shows from now on.
    fn shows(&mut self) {
        if !std::mem::replace(&mut self.counts, true) {
            light::SHOWING.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// It has nothing but nights, and there are pictures by now.
    fn has_only_now_some(&self) -> bool {
        self.only_nights() && self.ready.as_ref().is_none_or(|r| r.light.world.is_empty()) && !Lights(&self.disk).names().is_empty()
    }

    /// The one after the one that shows.
    pub fn get_next(&mut self) {
        let next = self.order.next(self.now.world.is_empty());
        let (tx, rx) = mpsc::channel();
        let (now, calm, disk) = (self.now.clone(), self.calm, self.disk.clone());
        self.nights += 1;
        let nights = self.nights;
        let run = move || {
            let light = match &next {
                Next::Night => night(nights),
                Next::Picture(name) => match Lights(&disk).read(name) {
                    Some(light) => light,
                    None => return drop(tx.send(Err(name.clone()))),
                },
            };
            let light = Arc::new(light);
            let both = Arc::new(if calm { light::both(&light, &Light { world: String::new(), who: light::Who::default(), gaussians: Gaussians::default(), sky: light.sky.clone() }) } else { light::both(&now, &light) });
            let _ = tx.send(Ok(Ready { light, both }));
        };
        self.coming = std::thread::Builder::new().name("launching-next".into()).spawn(run).is_ok().then_some(rx);
    }

    /// What was got ready, taken in; a file that cannot be read is passed over.
    pub fn turn(&mut self) {
        let Some(coming) = &self.coming else { return };
        match coming.try_recv() {
            Ok(Ok(ready)) => (self.ready, self.coming) = (Some(ready), None),
            Ok(Err(name)) => {
                self.order.forget(&name);
                self.get_next();
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.coming = None,
        }
    }

    /// The next one, if it is ready: it shows from now on.
    pub fn take(&mut self) -> Option<Arc<Capture>> {
        let ready = self.ready.take()?;
        self.now = ready.light;
        Some(ready.both)
    }

    /// Nothing but nights are left to show.
    pub fn only_nights(&self) -> bool {
        self.order.names.is_empty() && self.now.world.is_empty()
    }

    /// Whether the next one is ready.
    pub fn is_ready(&self) -> bool {
        self.ready.is_some()
    }

    /// The world whose picture shows; none for a night.
    pub fn world(&self) -> Option<&str> {
        Some(self.now.world.as_str()).filter(|w| !w.is_empty())
    }

    /// Nothing more is got ready.
    pub fn stop(&mut self) {
        (self.coming, self.ready) = (None, None);
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        if self.counts {
            light::SHOWING.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

enum Stage {
    /// A picture stays from then (once it was whole); before the first there is nothing to wait for.
    Stays { since: Option<Instant>, long: Duration },
    /// What was got ready is on its way to the graphics card.
    Loading,
    Changing,
    /// Reduced motion: it fades to dark.
    Fading,
}

pub struct Show {
    view: View,
    queue: Queue,
    stage: Stage,
    /// The one before the one that shows, whose name stays until the wave is there.
    before: Option<Arc<Light>>,
    calm: bool,
    began: Instant,
    first: Option<Duration>,
    shown: u32,
    leaving: bool,
}

impl Show {
    pub fn begin(key: &str, calm: bool) -> Self {
        Self {
            view: View::far(&format!("{key}.launching"), FAR_M),
            queue: Queue::begin(calm),
            stage: Stage::Stays { since: None, long: Duration::ZERO },
            before: None,
            calm,
            began: Instant::now(),
            first: None,
            shown: 0,
            leaving: false,
        }
    }

    /// Before it is wanted: its device and programs are made and its first picture is read, and nothing of it is up.
    pub fn prepare(&mut self, steamvr: &vr::Client) {
        self.queue.turn();
        if self.view.error.is_none() {
            self.view.warm_up(steamvr);
        }
    }

    /// It is wanted from now on.
    pub fn starts(&mut self) {
        self.began = Instant::now();
        self.queue.shows();
    }

    pub fn calm(&self) -> bool {
        self.calm
    }

    /// What it got ready is a night, and there are pictures by now.
    pub fn has_only_now_some(&self) -> bool {
        self.queue.has_only_now_some()
    }

    /// The world whose picture is around the person.
    pub fn world(&self) -> Option<&str> {
        self.queue.world().filter(|_| !self.leaving)
    }

    /// The picture there is to name at `reaches` metres from the person: the next one's from when its wave is there. None for a night, none before the
    /// first and none once it goes.
    pub fn named(&self, reaches: f32) -> Option<&Light> {
        let there = self.view.change_reach().is_some_and(|far| far >= reaches);
        named(&self.stage, self.calm, there, self.before.as_deref(), &self.queue.now).filter(|_| !self.leaving)
    }

    /// One turn.
    pub fn update(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client) {
        self.view.update(overlay, steamvr);
        if self.leaving {
            return;
        }
        if self.view.wants_room() || self.view.error.is_some() {
            // No room for it in SteamVR, or no graphics card for it: the dark ground alone is there.
            log_info!("launching show: without pictures: {why}", why = self.view.error.clone().unwrap_or_else(|| "SteamVR has no room".into())); // i18n: not shown (the log)
            self.leave();
            return;
        }
        self.queue.turn();
        let now = Instant::now();
        let light = crate::overlay::launching::wave_light();
        match &mut self.stage {
            Stage::Stays { since, long } => {
                let first = !self.view.active();
                let over = first || self.view.shows_whole() && now.saturating_duration_since(*since.get_or_insert(now)) >= *long;
                if !over {
                    return;
                }
                if !self.queue.is_ready() {
                    return;
                }
                if first {
                    self.before = None;
                    let Some(both) = self.queue.take() else { return };
                    self.view.show_changing(overlay, steamvr, both, light);
                } else if self.calm {
                    self.view.hide();
                    self.stage = Stage::Fading;
                    return;
                } else {
                    // (Asked first: one taken is the one that shows, and what comes after it begins from it.)
                    if !self.view.takes_next() {
                        return;
                    }
                    self.before = Some(self.queue.now.clone());
                    let Some(both) = self.queue.take() else { return };
                    self.view.change_to(both, light);
                }
                self.stage = Stage::Loading;
            }
            Stage::Loading => {
                if self.calm {
                    if self.view.shows_whole() {
                        self.whole(now);
                    }
                } else if self.view.change_starts() {
                    self.stage = Stage::Changing;
                }
            }
            Stage::Changing => {
                if self.view.changed() {
                    self.whole(now);
                }
            }
            Stage::Fading => {
                if self.view.off() {
                    self.stage = Stage::Stays { since: None, long: Duration::ZERO };
                }
            }
        }
    }

    /// The next one is whole around the person: it stays a while, and the one after it is got ready.
    fn whole(&mut self, now: Instant) {
        self.shown += 1;
        self.first.get_or_insert(now.saturating_duration_since(self.began));
        self.stage = Stage::Stays { since: None, long: STAYS };
        // (With reduced motion, one night does not fade to dark for another.)
        if !(self.calm && self.queue.only_nights()) {
            self.queue.get_next();
        }
    }

    pub fn publish(&mut self, overlay: &vr::Overlay) {
        self.view.publish(overlay);
    }

    /// The view turns at its own pace while it shows.
    pub fn view(&self) -> &View {
        &self.view
    }

    /// It goes, with a short fade.
    pub fn leave(&mut self) {
        if !std::mem::replace(&mut self.leaving, true) {
            log_info!("launching show: {n} shown, the first whole after {ms} ms", n = self.shown, ms = self.first.map_or(0, |f| f.as_millis())); // i18n: not shown (the log)
            self.view.hide();
            self.queue.stop();
        }
    }

    /// Nothing of it shows any more: it can be let go of ([`Show::destroy`]).
    pub fn gone(&self) -> bool {
        self.leaving && self.view.off()
    }

    /// Everything of it goes: its overlays, its thread, its graphics card's memory.
    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.view.destroy(overlay);
    }
}

/// [`Show::named`], of what there is: `there`, the wave has come as far as the name.
fn named<'a>(stage: &Stage, calm: bool, there: bool, before: Option<&'a Light>, now: &'a Light) -> Option<&'a Light> {
    let light = match stage {
        Stage::Stays { long, .. } => Some(now).filter(|_| !long.is_zero()),
        // (With reduced motion there is dark between two, with nothing to name.)
        Stage::Loading | Stage::Changing if calm => None,
        Stage::Fading => None,
        Stage::Loading => before,
        Stage::Changing => if there { Some(now) } else { before },
    };
    light.filter(|l| !l.world.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name goes with its picture: the one before stays until the wave is there, the nights have none, and reduced motion names none in the dark.
    #[test]
    fn a_picture_is_named_from_when_its_wave_is_there() {
        let of = |world: &str| Light { world: world.into(), ..night(1) };
        let (pines, pier, dark) = (of("Sample Pines"), of("Sample Pier"), night(2));
        let whole = Stage::Stays { since: None, long: STAYS };
        let name = |stage: &Stage, calm, there, before, now| named(stage, calm, there, before, now).map(|l| l.world.as_str());
        assert_eq!(name(&Stage::Stays { since: None, long: Duration::ZERO }, false, false, None, &pines), None, "before the first");
        assert_eq!(name(&Stage::Loading, false, false, None, &pines), None);
        assert_eq!(name(&Stage::Changing, false, false, None, &pines), None);
        assert_eq!(name(&Stage::Changing, false, true, None, &pines), Some("Sample Pines"));
        assert_eq!(name(&whole, false, true, None, &pines), Some("Sample Pines"));
        assert_eq!(name(&Stage::Loading, false, false, Some(&pines), &pier), Some("Sample Pines"));
        assert_eq!(name(&Stage::Changing, false, false, Some(&pines), &pier), Some("Sample Pines"));
        assert_eq!(name(&Stage::Changing, false, true, Some(&pines), &pier), Some("Sample Pier"));
        assert_eq!(name(&Stage::Changing, false, true, Some(&pines), &dark), None);
        assert_eq!(name(&whole, false, true, Some(&pines), &dark), None);
        assert_eq!(name(&whole, true, false, None, &pier), Some("Sample Pier"));
        for stage in [Stage::Fading, Stage::Loading, Stage::Changing] {
            assert_eq!(name(&stage, true, true, Some(&pines), &pier), None);
        }
    }

    #[test]
    fn the_least_lately_shown_come_first_and_one_alone_takes_turns_with_the_night() {
        let order = |names: &[&str]| Order { names: names.iter().map(|n| n.to_string()).collect(), at: 0 };
        let mut three = order(&["a", "b", "c"]);
        let seen: Vec<Next> = (0..4).map(|i| three.next(i == 0)).collect();
        assert_eq!(seen, ["a", "b", "c", "a"].map(|n| Next::Picture(n.into())));
        let mut one = order(&["a"]);
        assert_eq!([one.next(true), one.next(false), one.next(true)], [Next::Picture("a".into()), Next::Night, Next::Picture("a".into())]);
        assert_eq!(order(&[]).next(true), Next::Night);
        three.forget("b");
        assert_eq!(three.names.len(), 2);
    }

    #[test]
    fn a_night_has_points_all_around_and_none_on_the_floor_or_in_the_face() {
        let n = night(3);
        assert!(n.gaussians.len() > 1000 && n.sky.as_ref().unwrap().rgb.len() == SKY * SKY / 2);
        for m in &n.gaussians.means {
            assert!(m[1] > 0.3 && (m[0].powi(2) + m[2].powi(2) + (m[1] - 1.6).powi(2)).sqrt() > 1.2, "{m:?}");
        }
        for side in 0..4 {
            let there = n.gaussians.means.iter().filter(|m| ((m[0].atan2(m[2]) + std::f32::consts::PI) / std::f32::consts::FRAC_PI_2) as usize % 4 == side).count();
            assert!(there > 200, "{side}: {there}");
        }
        assert_ne!(night(3).gaussians.means[0], night(4).gaussians.means[0]);
    }

    /// Off SteamVR: what is read is got ready beside the overlay's loop, and a file that cannot be read is passed over.
    #[test]
    fn the_next_picture_is_got_ready_from_the_disk_alone() {
        let dir = std::env::temp_dir().join(format!("orbiters-show-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let disk = Arc::new(Disk::new(dir.clone(), 1 << 30, 0));
        let mut picture = night(9);
        picture.world = "Made-up world".into();
        let about = super::super::cache::Validators { url: "light".into(), ..Default::default() };
        assert!(disk.write("1-s1-0-0-light", &picture.file(), &about));
        let mut queue = Queue::of(false, disk);
        let ready = queue.coming.take().unwrap().recv_timeout(Duration::from_secs(20)).unwrap().ok().unwrap();
        assert_eq!(ready.light.world, "Made-up world");
        assert_eq!(ready.both.gaussians.len(), queue.now.gaussians.len() + picture.gaussians.len());
        assert_eq!(queue.world(), None, "the night has no name");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
