//! The worn avatar standing on Home (batch 1252): which avatar is worn, its character read from one of this computer's Unity
//! projects (`orbiters_projects::character`) on a worker, given to the window's picture of it ([`view`]), and let go of again.
//! Where it stands, its name and the gallery of animations are Home's (`pages/home/figure.rs`).
//!
//! Nothing is read, made or drawn while Home is not in front, while its switch is off, or when no project of this computer has
//! the avatar. A project saved again is followed while Home shows; one that cannot be read leaves Home as it is, with why in the
//! log.

pub mod own;
pub mod stills;
pub mod view;

use crate::state::Snapshot;
use orbiters_character::format::Character;
use orbiters_character::ANIMATIONS;
use orbiters_core::settings::HomeSettings;
use orbiters_projects::character::{self, Source};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use view::{Ground, Lane, View};

/// How often the project's file is looked at while the character shows.
const LOOK_EVERY: Duration = Duration::from_secs(10);
/// Reading one avatar gives up after this.
const READS_FOR: Duration = Duration::from_secs(120);

/// How long it is kept made while the window is too narrow for it (one being resized gets it back at once).
const CROWDED_FOR: Duration = Duration::from_secs(15);

/// `ORBITERS_SHOW_CHARACTER=<file>`: a developer's look at one character ([`Character::write`]), without a project or an account.
pub fn from_file() -> Option<Arc<Character>> {
    let file = std::env::var_os("ORBITERS_SHOW_CHARACTER")?;
    match std::fs::read(&file).map_err(anyhow::Error::from).and_then(|b| Character::read(&b)) {
        Ok(c) => Some(Arc::new(c)),
        Err(e) => {
            log_info!("home character: the file to show was not read: {why}", why = format!("{e:#}")); // i18n: not shown (the log)
            None
        }
    }
}

/// A file as it was last seen: when it was written, and how long it is.
type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = path.metadata().ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// What a worker found.
enum Found {
    /// No project of this computer has it.
    Nowhere,
    Ready(Arc<Character>),
    /// Why it cannot be shown (the log's).
    Failed(String),
    /// Looked at again: as it was.
    Same,
}

/// The files an answer came from: another of either is looked at again.
#[derive(Clone, Debug, Default, PartialEq)]
struct From {
    source: Option<Source>,
    file: Stamp,
    /// Every file it was read from, in one number (`character::files_now`).
    files: Option<u64>,
    /// The projects known on this computer.
    projects: Stamp,
}

/// Tells the worker it was made for to stop, once it is let go of.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Answer {
    avatar: String,
    from: From,
    found: Found,
    /// What the person made theirs in the animations, the first time, and the folder it is kept in.
    own: Option<(PathBuf, own::Found)>,
}

/// Finds an avatar in this computer's projects, and reads it: the projects' own (`orbiters_projects::character`), or a test's.
#[derive(Clone)]
struct Reader {
    projects: PathBuf,
    /// Where what the person made theirs is kept.
    own: PathBuf,
    find: Arc<dyn Fn(&str) -> Option<Source> + Send + Sync>,
    files: Arc<dyn Fn(&Source) -> Option<u64> + Send + Sync>,
    load: Arc<dyn Fn(&Source, Arc<AtomicBool>) -> Result<Arc<Character>, String> + Send + Sync>,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            projects: orbiters_projects::data_dir().join("unity-projects.json"),
            own: orbiters_core::paths::home_dir(),
            find: Arc::new(|avatar| character::find(avatar, &orbiters_projects::discovery::cached().projects)),
            files: Arc::new(character::files_now),
            load: Arc::new(|source, cancel| {
                let limits = character::Limits { cancel: Some(cancel), ..character::Limits::new(READS_FOR) };
                character::load(source, &limits).map_err(|e| format!("{e:#}"))
            }),
        }
    }
}

impl Reader {
    /// `before`: what the last answer came from, when it is only looked at again.
    fn read(&self, avatar: &str, before: Option<&From>, cancel: Arc<AtomicBool>) -> Answer {
        let projects = stamp(&self.projects);
        if let Some(b) = before {
            let file = b.source.as_ref().and_then(|s| stamp(&s.scene_or_prefab));
            if b.projects == projects && b.file == file && b.files == b.source.as_ref().and_then(|s| (self.files)(s)) {
                return Answer { avatar: avatar.into(), from: b.clone(), found: Found::Same, own: None };
            }
        }
        let source = (self.find)(avatar);
        let file = source.as_ref().and_then(|s| stamp(&s.scene_or_prefab));
        let files = source.as_ref().and_then(|s| (self.files)(s));
        let mut from = From { source: source.clone(), file, files, projects };
        let found = match source {
            None => Found::Nowhere,
            // The list of projects was written again, this one is as it was.
            Some(ref s) if before.is_some_and(|b| b.source.as_ref() == Some(s) && b.file == file && b.files == files) => Found::Same,
            Some(s) => match (self.load)(&s, cancel) {
                Ok(c) => {
                    // (What it was read from may be other files than before.)
                    from.files = (self.files)(&s);
                    Found::Ready(c)
                }
                Err(e) => Found::Failed(e),
            },
        };
        Answer { avatar: avatar.into(), from, found, own: None }
    }
}

/// The character of one window's Home.
#[derive(Default)]
pub struct Host {
    pub view: View,
    reader: Option<Reader>,
    /// The avatar asked for, and what its answer came from (`None` while it is read).
    avatar: Option<String>,
    from: Option<From>,
    /// The view has this avatar's character.
    has: Option<String>,
    link: Option<(Sender<Answer>, Receiver<Answer>)>,
    /// A worker is on its way for this avatar; it is told to stop here.
    working: Option<(String, Stop)>,
    looked: Option<Instant>,
    asleep: bool,
    /// Since when the window has had no room for it.
    crowded: Option<Instant>,
    /// The animation it plays, once one was given to it.
    playing: Option<String>,
    /// Drawn with shapes in the character's place (the screenshot review).
    stand_in: Option<fn(&egui::Painter, Lane)>,
    /// Given its character by hand (the same, or a developer's file): nobody's avatar is followed.
    given: Option<Arc<Character>>,
    looked_for_file: bool,
    /// The gallery's pictures, while it is open.
    stills: Option<stills::Stills>,
    own: own::Own,
}

/// Whether `id` is one of the animations.
pub fn is_animation(id: &str) -> bool {
    ANIMATIONS.iter().any(|a| a.id == id)
}

/// The animation to open with: the last one chosen, or with "a different one each time" another than that one, by `chance`.
pub fn opening(settings: &HomeSettings, chance: u64) -> &'static str {
    let saved = ANIMATIONS.iter().position(|a| a.id == settings.animation).unwrap_or(0);
    let at = match settings.different_each_time {
        true => (saved + 1 + (chance % (ANIMATIONS.len() as u64 - 1)) as usize) % ANIMATIONS.len(),
        false => saved,
    };
    ANIMATIONS[at].id
}

/// The avatar whose character Home shows: the one worn, unless it is switched off or drawn plainly (Optimized).
fn wanted(snap: &Snapshot) -> Option<&str> {
    if !snap.settings.home.character || snap.settings.orbit.rendering.is_optimized() {
        return None;
    }
    crate::parts::public_avatars::worn_now(snap).filter(|id| orbiters_core::contracts::avatar_gun::is_avatar_id(id))
}

impl Host {
    /// Home is in front, once a frame: another avatar worn is read, a project saved again is read again, and what came is shown.
    /// `choose` keeps the animation it opened with, when that is another than the one saved.
    pub fn follow(&mut self, ctx: &egui::Context, snap: &Snapshot, choose: impl FnOnce(&'static str)) {
        if self.stand_in.is_some() {
            return;
        }
        if let Some(c) = &self.given {
            if self.view.is_empty() {
                self.view.set_character(ctx, Some(c.clone()));
            }
            return;
        }
        if !std::mem::replace(&mut self.looked_for_file, true) {
            if let Some(c) = from_file() {
                self.give(ctx, c, opening(&snap.settings.home, 0));
                return;
            }
        }
        self.take(ctx, snap, choose);
        let want = wanted(snap).map(str::to_string);
        if want != self.avatar {
            self.working = None;
            self.avatar = want.clone();
            self.from = None;
            if want.is_none() {
                self.let_go(ctx);
            }
        }
        let Some(avatar) = want else { return };
        if self.working.is_some() {
            return;
        }
        // Seen again after it let everything go: read once more, from what the reader kept of it.
        if self.has.is_some() && self.view.is_empty() {
            self.from = None;
        }
        let look = self.from.is_some();
        if look && self.looked.is_some_and(|at| at.elapsed() < LOOK_EVERY) {
            return;
        }
        self.looked = Some(Instant::now());
        let cancel = Arc::new(AtomicBool::new(false));
        let (reader, before) = (self.reader.get_or_insert_with(Reader::default).clone(), self.from.clone());
        let (tx, ctx, stop, of) = (self.link.get_or_insert_with(channel).0.clone(), ctx.clone(), cancel.clone(), avatar.clone());
        let known = self.own.known;
        let spawned = std::thread::Builder::new().name("home-character".into()).spawn(move || {
            let own = (!known).then(|| (reader.own.clone(), own::read(&reader.own)));
            let answer = Answer { own, ..reader.read(&of, before.as_ref(), stop) };
            // (Nothing new to show: no frame for it.)
            let news = !matches!(answer.found, Found::Same);
            let _ = tx.send(answer);
            if news {
                ctx.request_repaint();
            }
        });
        if spawned.is_ok() {
            self.working = Some((avatar, Stop(cancel)));
        }
    }

    /// What the workers found.
    fn take(&mut self, ctx: &egui::Context, snap: &Snapshot, choose: impl FnOnce(&'static str)) {
        let answers: Vec<Answer> = self.link.as_ref().map(|(_, rx)| rx.try_iter().collect()).unwrap_or_default();
        let mut choose = Some(choose);
        for answer in answers {
            if self.working.as_ref().is_some_and(|w| w.0 == answer.avatar) {
                self.working = None;
            }
            if let Some((folder, found)) = answer.own.filter(|_| !self.own.known) {
                self.own.found(folder, found);
                self.view.set_extras(self.own.extras());
            }
            // One asked for before another was worn.
            if self.avatar.as_deref() != Some(answer.avatar.as_str()) {
                continue;
            }
            let looked_again = self.from.is_some();
            self.from = Some(answer.from);
            match answer.found {
                Found::Same => {}
                Found::Nowhere => self.let_go(ctx),
                Found::Failed(why) => {
                    log_info!("home character: the avatar worn is not shown: {why}", why = why); // i18n: not shown (the log)
                    // Caught while Unity was writing it: the one shown stays, and it is looked at again.
                    if !looked_again {
                        self.let_go(ctx);
                    }
                }
                Found::Ready(character) => {
                    if !character.left_out.is_empty() {
                        let some: Vec<&str> = character.left_out.iter().take(12).map(String::as_str).collect();
                        log_info!("home character: {count} things of the avatar are not shown: {some}", count = character.left_out.len(), some = some.join("; ")); // i18n: not shown (the log)
                    }
                    self.view.set_character(ctx, Some(character));
                    // An avatar put on comes in; the same one saved again goes on as it was.
                    if self.has.as_deref() != Some(answer.avatar.as_str()) {
                        self.has = Some(answer.avatar);
                        let id = match self.playing.as_deref() {
                            Some(id) => ANIMATIONS.iter().find(|a| a.id == id).map_or(ANIMATIONS[0].id, |a| a.id),
                            None => {
                                let chance = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64);
                                opening(&snap.settings.home, chance)
                            }
                        };
                        if id != snap.settings.home.animation {
                            if let Some(choose) = choose.take() {
                                choose(id);
                            }
                        }
                        self.play(id);
                    }
                }
            }
        }
    }

    /// Plays an animation from its beginning, and stays with it.
    pub fn play(&mut self, id: &str) {
        self.playing = Some(id.to_string());
        self.view.play(id);
    }

    /// What the person drew for it and who it holds.
    pub fn own(&self) -> &own::Own {
        &self.own
    }

    /// It draws this on the glass, at once; nothing: what it draws by itself.
    pub fn draw(&mut self, strokes: own::Strokes) {
        self.own.draw(strokes);
        self.show_own();
    }

    /// It holds the model of this file, as soon as that is read.
    pub fn bring(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.own.bring(ctx, path);
    }

    /// What was brought is there, once a frame.
    pub fn take_own(&mut self) {
        if self.own.take() {
            self.show_own();
        }
    }

    /// It holds the shark again.
    pub fn shark(&mut self) {
        self.own.shark();
        self.show_own();
    }

    /// The animation that shows what changed goes on where that is about to be seen.
    fn show_own(&mut self) {
        let extras = self.own.extras();
        let playing = self.playing.clone().and_then(|id| orbiters_character::acts::act(&id));
        let again = playing.filter(|a| extras.mark(a) != self.view.extras().mark(a));
        self.view.set_extras(extras);
        if let Some(a) = again {
            self.view.play_from(a.id, orbiters_character::extras::shows_at(a));
        }
    }

    /// The gallery is open, once a frame: its pictures are read or drawn, in this look of the window.
    pub fn picture_all(&mut self, ctx: &egui::Context, look: &str) {
        let Some(avatar) = self.has.as_deref() else { return };
        // (One given by hand has no files: what it is made of stands for them.)
        let made_of = |c: &Arc<Character>| c.meshes.iter().map(|m| m.positions.len() as u64).sum::<u64>();
        let files = self.from.as_ref().and_then(|f| f.files).or_else(|| self.given.as_ref().map(made_of)).unwrap_or(0);
        let of = stills::Of { avatar, files, look };
        if !self.stills.as_ref().is_some_and(|s| s.is_of(&of, self.view.choice())) {
            let Some(twin) = self.view.twin() else { return };
            let at_once = orbiters_ui::glass::is_at_once(&twin.gpu.textures);
            self.stills = Some(stills::Stills::new(ctx, &of, self.view.choice(), twin, at_once, self.stills.take()));
        }
        if let Some(s) = &mut self.stills {
            s.take(ctx);
        }
    }

    /// The avatar in that animation, once there is a picture of it.
    pub fn picture(&self, id: &str) -> Option<egui::TextureId> {
        self.stills.as_ref()?.picture(id).map(egui::TextureHandle::id)
    }

    /// The gallery is closed: its pictures go.
    pub fn drop_pictures(&mut self) {
        self.stills = None;
    }

    /// The animation it has, or will have.
    pub fn playing<'a>(&'a self, settings: &'a HomeSettings) -> &'a str {
        self.playing.as_deref().unwrap_or(if is_animation(&settings.animation) { &settings.animation } else { ANIMATIONS[0].id })
    }

    /// It stands there: Home makes room for it.
    pub fn ready(&self) -> bool {
        self.stand_in.is_some() || (self.has.is_some() && self.view.ready())
    }

    /// The avatar worn is being read or made: it will stand there soon.
    pub fn preparing(&self) -> bool {
        !self.ready() && self.view.failed().is_none() && (self.has.is_some() || (self.working.is_some() && self.from.is_none()))
    }

    pub fn show(&mut self, ui: &mut egui::Ui, page: egui::Rect, lane: Lane, ground: &Ground) {
        match self.stand_in {
            Some(draw) => draw(ui.painter(), lane),
            None if self.has.is_some() => {
                (self.asleep, self.crowded) = (false, None);
                self.view.show(ui, page, lane, ground);
            }
            None => {}
        }
    }

    /// The window has no room for it, once a frame: nothing is read, and after a while the graphics card has it back.
    pub fn no_room(&mut self) {
        if self.awake() && self.crowded.get_or_insert_with(Instant::now).elapsed() > CROWDED_FOR {
            self.unseen();
        }
    }

    /// Home was left for a while, or the window is not seen (`pages/lifecycle.rs`): what it has on the graphics card goes.
    pub fn unseen(&mut self) -> bool {
        let had = !self.asleep && self.has.is_some();
        if had {
            self.asleep = true;
            self.view.sleep();
        }
        had
    }

    pub fn awake(&self) -> bool {
        !self.asleep && self.has.is_some()
    }

    fn let_go(&mut self, ctx: &egui::Context) {
        if self.has.take().is_some() {
            self.view.set_character(ctx, None);
        }
    }

    /// Something made up stands in the lane (the screenshot review), `playing` this animation.
    pub fn stand_in(&mut self, draw: fn(&egui::Painter, Lane), playing: &str) {
        self.stand_in = Some(draw);
        self.playing = Some(playing.into());
    }

    /// `character` is shown, whoever wears what (the screenshot review), `playing` this animation.
    pub fn give(&mut self, ctx: &egui::Context, character: Arc<Character>, playing: &str) {
        (self.given, self.has) = (Some(character.clone()), Some(character.avatar_id.clone()));
        self.view.set_character(ctx, Some(character));
        self.play(playing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::public_avatars::Wears;
    use std::sync::Mutex;

    fn id(n: u8) -> String {
        format!("avtr_00000000-0000-4000-8000-0000000000{n:02}")
    }

    fn wearing(n: u8) -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        s.public_avatars.wears = Some(Wears { user: None, avatar: id(n) });
        s
    }

    /// The last one chosen comes back; "a different one each time" never opens with the same one twice, and each of the others can come.
    #[test]
    fn it_opens_with_the_animation_chosen_or_with_another_each_time() {
        let mut home = HomeSettings::default();
        assert_eq!(opening(&home, 5), "headphones-on");
        home.animation = "stroll-in".into();
        assert_eq!(opening(&home, 5), "stroll-in");
        home.animation = "one that is no more".into();
        assert_eq!(opening(&home, 5), ANIMATIONS[0].id);
        home.different_each_time = true;
        home.animation = "too-cool".into();
        let seen: std::collections::HashSet<_> = (0..40).map(|n| opening(&home, n)).collect();
        assert!(seen.len() == ANIMATIONS.len() - 1 && !seen.contains("too-cool"));
        // Kept in the settings with the rest of Home.
        let (kept, left_out) = orbiters_core::settings::Settings::default().patched(&serde_json::json!({"home": {"animation": "nose-boop", "different_each_time": true}}));
        assert!(left_out.is_empty() && kept.home.animation == "nose-boop" && kept.home.different_each_time && kept.home.character);
    }

    /// Nothing for an avatar no project has; the character for one that is there; another worn is read in its place; switched off,
    /// it goes. A project saved again is read again, and one that cannot be read leaves what is shown.
    #[test]
    fn follows_the_avatar_worn_and_its_project() {
        let dir = std::env::temp_dir().join(format!("orbiters-home-character-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let scene = dir.join("Scene.unity");
        std::fs::write(&scene, "one").unwrap();
        let drawn: own::Strokes = vec![vec![[0.25, 0.25], [0.75, 0.75]]];
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::write(dir.join("home/drawing.json"), serde_json::to_vec(&drawn).unwrap()).unwrap();
        let broken = Arc::new(AtomicBool::new(false));
        let loads = Arc::new(Mutex::new(Vec::<String>::new()));
        let files = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.join("home"),
            find: {
                let (dir, scene) = (dir.clone(), scene.clone());
                Arc::new(move |a| (a != id(9)).then(|| Source { project: dir.clone(), scene_or_prefab: scene.clone(), object: "Fox".into(), avatar_id: a.into() }))
            },
            files: {
                let files = files.clone();
                Arc::new(move |_| Some(files.load(Ordering::Relaxed)))
            },
            load: {
                let (broken, loads) = (broken.clone(), loads.clone());
                Arc::new(move |s, _| {
                    loads.lock().unwrap().push(s.avatar_id.clone());
                    if broken.load(Ordering::Relaxed) { Err("half written".into()) } else { Ok(Arc::new(Character::default())) }
                })
            },
        };
        let ctx = egui::Context::default();
        let mut host = Host { reader: Some(reader), ..Host::default() };
        let until = |host: &mut Host, snap: &Snapshot, what: &dyn Fn(&Host) -> bool| {
            (0..400).any(|_| {
                host.follow(&ctx, snap, |_| {});
                what(host) || {
                    std::thread::sleep(Duration::from_millis(5));
                    false
                }
            })
        };
        assert!(until(&mut host, &wearing(9), &|h| h.from.is_some()));
        assert!(!host.ready() && !host.preparing() && loads.lock().unwrap().is_empty());
        assert!(until(&mut host, &wearing(1), &|h| h.has.as_deref() == Some(id(1).as_str())));
        // (No graphics card here: the view makes nothing of it, and Home says that it is on its way.)
        assert!(!host.ready() && host.preparing());
        assert_eq!(host.playing.as_deref(), Some("headphones-on"));
        // What was drawn for it is there with the first avatar, and what is drawn now is kept.
        assert_eq!(host.view.extras().drawing, orbiters_character::extras::Drawing::new(&drawn).map(Arc::new));
        host.draw(vec![]);
        assert!(host.view.extras().drawing.is_none() && own::tests::until(|| !dir.join("home/drawing.json").exists()));
        // Another animation chosen stays through a change of avatar.
        host.play("nose-boop");
        assert!(until(&mut host, &wearing(2), &|h| h.has.as_deref() == Some(id(2).as_str())));
        assert_eq!(host.playing.as_deref(), Some("nose-boop"));
        assert_eq!(*loads.lock().unwrap(), [id(1), id(2)]);
        // Looked at again: the file is as it was, nothing is read.
        host.looked = None;
        assert!(until(&mut host, &wearing(2), &|h| h.working.is_none()));
        assert_eq!(loads.lock().unwrap().len(), 2);
        // A material of it saved, the scene as it was: read again, once.
        files.store(2, Ordering::Relaxed);
        for _ in 0..2 {
            host.looked = None;
            assert!(until(&mut host, &wearing(2), &|h| h.working.is_none()));
        }
        assert_eq!(loads.lock().unwrap().len(), 3);
        // Saved while it cannot be read: what is shown stays.
        broken.store(true, Ordering::Relaxed);
        std::fs::write(&scene, "two and more").unwrap();
        host.looked = None;
        assert!(until(&mut host, &wearing(2), &|h| h.working.is_none() && loads.lock().unwrap().len() == 4));
        assert!(host.has.is_some());
        broken.store(false, Ordering::Relaxed);
        std::fs::write(&scene, "three and even more").unwrap();
        host.looked = None;
        assert!(until(&mut host, &wearing(2), &|h| h.working.is_none() && loads.lock().unwrap().len() == 5));
        // Switched off, or drawn plainly: nothing.
        let mut off = wearing(2);
        off.settings.home.character = false;
        host.follow(&ctx, &off, |_| {});
        assert!(!host.ready() && host.has.is_none() && host.avatar.is_none());
        // An avatar that cannot be read at first leaves Home as it is.
        broken.store(true, Ordering::Relaxed);
        assert!(until(&mut host, &wearing(3), &|h| h.from.is_some()));
        assert!(!host.ready() && !host.preparing());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Home left for a while: the graphics card gets back what it had, once.
    #[test]
    fn it_lets_the_graphics_card_go_once() {
        let mut host = Host { has: Some(id(1)), ..Host::default() };
        assert!(host.awake() && host.unseen() && !host.awake() && !host.unseen());
        assert!(!Host::default().awake());
    }
}
