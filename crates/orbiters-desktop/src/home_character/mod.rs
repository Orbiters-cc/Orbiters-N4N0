//! The worn avatar standing on Home (batch 1252): which avatar is worn, its character read from one of this computer's Unity
//! projects (`orbiters_projects::character`) on a worker, given to the window's picture of it ([`view`]), and let go of again.
//! Where it stands, its name and the gallery of animations are Home's (`pages/home/figure.rs`).
//!
//! One that only another computer of the person's has the project of comes from there ([`elsewhere`]).
//!
//! Nothing is read, made or drawn while Home is not in front, while its switch is off, or when no computer has the avatar. A project saved again is followed while Home shows; one that cannot be read leaves Home as it is, with why in the
//! log.

mod at_hand;
pub mod copies;
pub mod ahead;
pub mod beside;
mod choice;
mod early;
pub mod out;
pub mod elsewhere;
pub mod kept;
pub mod menu;
pub mod own;
pub mod sliders;
pub(crate) mod stand_in;
pub mod standing;
pub mod stills;
pub mod view;
mod wait;

use crate::parts::on_home::{on_home as wanted, shows};
use crate::parts::public_avatars::wearer;
use crate::state::Snapshot;
use choice::Choice;
use orbiters_character::format::Character;
use orbiters_character::ANIMATIONS;
use orbiters_core::app_log::fault;
use orbiters_core::settings::HomeSettings;
use orbiters_projects::character::{self, packed::Folders, Set, Sooner, Source, Wearing};
use orbiters_character::parts::{Is, Looks};
use orbiters_character::swings::Swing;
pub use orbiters_character::parts::Part;
pub use out::Waits;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use copies::Copies;
use elsewhere::{Asks, Came, Look, Parts};
use kept::Kept;
use std::collections::BTreeSet;
use standing::Standing;
use orbiters_character::clock::takes;
use view::{Ground, Lane, View};

/// How often the project's file is looked at while the character shows.
const LOOK_EVERY: Duration = Duration::from_secs(10);
/// Reading one avatar gives up after this.
const READS_FOR: Duration = Duration::from_secs(120);

/// How long it is kept made while the window is too narrow for it (one being resized gets it back at once).
const CROWDED_FOR: Duration = Duration::from_secs(15);

/// A read that takes longer than this shows the avatar's picture meanwhile; most are over before.
const WAITS_FOR: Duration = Duration::from_millis(700);

/// `ORBITERS_SHOW_CHARACTER=<file>`: a developer's look at one character ([`Character::write`]), without a project or an account.
pub fn from_file() -> Option<Arc<Character>> {
    let file = std::env::var_os("ORBITERS_SHOW_CHARACTER")?;
    match std::fs::read(&file).map_err(anyhow::Error::from).and_then(|b| Character::read(&b)) {
        Ok(mut c) => {
            c.leave_out(&c.n4n0_parts());
            Some(Arc::new(c))
        }
        Err(e) => {
            log_info!("home character: the file to show was not read: {why}", why = format!("{e:#}")); // i18n: not shown (the log)
            None
        }
    }
}

/// `ORBITERS_HOME_GAME=<file>`: a developer's switch, a game runs while that file is there; to measure what is let go of.
fn is_told_a_game_runs(ctx: &egui::Context) -> bool {
    static FILE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let file = FILE.get_or_init(|| std::env::var_os("ORBITERS_HOME_GAME").filter(|_| orbiters_home::developer_switches()).map(PathBuf::from));
    file.as_ref().is_some_and(|f| {
        ctx.request_repaint_after(Duration::from_millis(500));
        f.exists()
    })
}

/// A file as it was last seen: when it was written, and how long it is.
type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = path.metadata().ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// A character, its parts, and what the person switched on and off of them.
struct Dressed {
    character: Arc<Character>,
    parts: Vec<Part>,
    choice: Choice,
}

impl Dressed {
    /// What a page shows of it: without what N4N0 itself put on it. `parts`: none, when the character came without a list.
    fn new(mut character: Arc<Character>, parts: Option<Vec<Part>>, choice: Choice) -> Self {
        let ours = character.n4n0_parts();
        if !ours.is_empty() {
            Arc::make_mut(&mut character).leave_out(&ours);
        }
        let mut parts = parts.map_or_else(|| character.parts(), |p| character.only_seen(p));
        character.start_off(&mut parts);
        Self { character, parts, choice }
    }
}

/// What a worker found.
enum Found {
    /// No project of this computer has it.
    Nowhere,
    Ready(Dressed),
    /// The same, there sooner: with small pictures. The whole one follows.
    First(Dressed),
    /// As another version of this program read it: it stands there until it is read again.
    Before(Dressed),
    /// Why it cannot be shown (the log's).
    Failed(anyhow::Error),
    /// Looked at again: as it was.
    Same,
}

/// The files an answer came from: another of either is looked at again.
#[derive(Clone, Debug, Default, PartialEq)]
struct From {
    source: Option<Source>,
    file: Stamp,
    /// The parts that were read though the game has them off.
    on: BTreeSet<String>,
    /// How much of each shape it was read with, where that is not as in the game.
    shapes: Set,
    /// What its own menu was set to.
    menu: choice::Menu,
    /// Every file it was read from and what the game says of it, in one number (`character::files_now`).
    files: Option<u64>,
    /// The projects known on this computer.
    projects: Stamp,
    /// The one of another computer's that is shown.
    came: Option<Came>,
    /// It could not be read, and stands there as another version of this program did: it is read again at the next look, whatever its
    /// files say.
    old: bool,
    /// There was no memory for it: so is this one.
    later: bool,
}

impl From {
    fn again(&self) -> bool {
        self.old || self.later
    }

    /// It was read as it is worn now.
    fn is_as(&self, choice: &Choice) -> bool {
        self.on == *choice.on() && self.shapes == *choice.shapes() && self.menu == *choice.menu()
    }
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
    /// What the link is to know of what it brought.
    says: Option<orbiters_avatar_link::Command>,
    /// What is written of it once it is handed over.
    keep: Option<character::Keep>,
}

type Link = (Sender<Answer>, Receiver<Answer>);

/// The window to wake for an answer, once there is one.
type Wake = Arc<OnceLock<egui::Context>>;

/// What a worker is sent for: to read one avatar, or to look at it again.
struct Errand {
    reader: Reader,
    avatar: String,
    before: Option<From>,
    heard: Option<Option<Parts>>,
    /// The account that wears it.
    user: Option<String>,
    /// What is switched on and off of it on the page; none: as it was kept.
    choice: Option<Choice>,
    /// What the person made theirs was read already.
    known: bool,
    chosen: Option<(String, Option<Source>)>,
    cancel: Arc<AtomicBool>,
    tx: Sender<Answer>,
    wake: Wake,
}

impl Errand {
    fn run(self) {
        let Self { reader, avatar: of, before, heard, user, choice, known, chosen, cancel: gone, tx, wake } = self;
        let wake = || {
            if let Some(ctx) = wake.get() {
                ctx.request_repaint();
            }
        };
        if let Some((avatar, copy)) = chosen {
            reader.copies.choose(&avatar, copy);
        }
        let own = (!known).then(|| (reader.own.clone(), own::read(&reader.own)));
        // (One that stands there already is not to be seen with small pictures again.)
        let mut first = |found| {
            if before.is_none() && !gone.load(Ordering::Relaxed) {
                let _ = tx.send(Answer { avatar: of.clone(), from: From::default(), found, own: None, says: None, keep: None });
                wake();
            }
        };
        let mut answer = Answer { own, ..reader.read(&of, user.as_deref(), choice, before.as_ref(), heard.as_ref(), gone.clone(), &mut first) };
        let keep = answer.keep.take();
        // (Told to stop: another avatar is worn, or a game runs. This is no answer.)
        if gone.load(Ordering::Relaxed) {
            return;
        }
        // (Nothing new to show: no frame for it.)
        let news = !matches!(answer.found, Found::Same) || answer.says.is_some();
        let _ = tx.send(answer);
        if news {
            wake();
        }
        // (Written when it is on its way to the page: somebody waits for that.)
        if let Some(Err(e)) = keep.map(character::Keep::write) {
            log_info!("home character: the avatar could not be kept: {why}", why = e.root_cause().to_string()); // i18n: not shown (the log)
        }
    }
}

/// What a page can say of the avatar worn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// It stands there, is about to, or there is nothing to say.
    Nothing,
    /// It has been read for a while.
    Reading,
    /// A game runs: it stands there as a picture, or not at all.
    Resting,
    /// No project of this computer has it.
    Nowhere,
    /// No project known has it, and those of this computer are being looked for.
    Looking,
    /// Its project has it, and it could not be read or cannot stand.
    Unreadable,
    /// Only another computer of the person's has it.
    Elsewhere(elsewhere::Line),
}

/// Finds an avatar in this computer's projects, and reads it: the projects' own (`orbiters_projects::character`), or a test's.
#[derive(Clone)]
struct Reader {
    projects: PathBuf,
    /// Where what the person made theirs is kept.
    own: PathBuf,
    /// Where those of other computers are kept.
    folders: Folders,
    /// The copies chosen by hand.
    copies: Arc<Copies>,
    /// The parts switched on and off.
    choices: Arc<Kept<Choice>>,
    /// Where VRChat keeps how the avatars were left; none: where it does.
    game: Option<PathBuf>,
    find: Arc<dyn Fn(&str) -> Option<Source> + Send + Sync>,
    files: Arc<dyn Fn(&Source, &Wearing) -> Option<u64> + Send + Sync>,
    #[allow(clippy::type_complexity)]
    load: Arc<dyn Fn(&Source, &Wearing, Arc<AtomicBool>, character::First) -> anyhow::Result<character::Loaded> + Send + Sync>,
    #[allow(clippy::type_complexity)]
    shapes: Arc<dyn Fn(&Source, &Wearing, Arc<AtomicBool>) -> anyhow::Result<character::Shapes> + Send + Sync>,
    #[allow(clippy::type_complexity)]
    menu: Arc<dyn Fn(&Source, &Wearing, Arc<AtomicBool>) -> anyhow::Result<character::Menu> + Send + Sync>,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            projects: orbiters_projects::data_dir().join("unity-projects.json"),
            own: orbiters_core::paths::home_dir(),
            folders: Folders::default(),
            copies: Arc::new(Copies::new(orbiters_core::paths::home_dir())),
            choices: Arc::new(Kept::new(orbiters_core::paths::home_dir(), "avatar-parts.json")),
            game: None,
            find: Arc::new(|avatar| character::find(avatar, &orbiters_projects::discovery::cached().projects)),
            files: Arc::new(character::files_now),
            load: Arc::new(|source, wearing, cancel, first| {
                let limits = character::Limits { cancel: Some(cancel), ..character::Limits::new(READS_FOR) };
                character::load_first(source, wearing, &limits, first)
            }),
            shapes: Arc::new(|source, wearing, cancel| {
                let limits = character::Limits { cancel: Some(cancel), ..character::Limits::new(READS_FOR) };
                character::shapes(source, wearing, &limits)
            }),
            menu: Arc::new(|source, wearing, cancel| {
                let limits = character::Limits { cancel: Some(cancel), ..character::Limits::new(READS_FOR) };
                character::menu(source, wearing, &limits)
            }),
        }
    }
}

impl Reader {
    fn wearing(&self, avatar: &str, user: Option<&str>, choice: &Choice) -> Wearing {
        let (user, on) = (user.map(str::to_string), choice.on().clone());
        let mut wearing = match &self.game {
            Some(folder) => Wearing::at(Some(folder.clone()), avatar, user, on),
            None => Wearing::new(avatar, user, on),
        };
        wearing.shapes = choice.shapes().clone();
        wearing.set = choice.menu().keys().filter_map(|k| Some((k.clone(), choice.param(k)?))).collect();
        wearing
    }

    /// `before`: what the last answer came from, when it is only looked at again. `heard`: [`elsewhere::heard`]. `first`: is given what
    /// can be shown before the answer.
    #[allow(clippy::too_many_arguments)]
    fn read(&self, avatar: &str, user: Option<&str>, choice: Option<Choice>, before: Option<&From>, heard: Option<&Option<Parts>>, cancel: Arc<AtomicBool>, first: &mut dyn FnMut(Found)) -> Answer {
        let projects = stamp(&self.projects);
        let mut known_nowhere = false;
        let choice = choice.unwrap_or_else(|| self.choices.of(avatar).unwrap_or_default());
        let wearing = self.wearing(avatar, user, &choice);
        let files_now = |s: &Source| (self.files)(s, &wearing);
        if let Some(b) = before.filter(|b| !b.again()) {
            let file = b.source.as_ref().and_then(|s| stamp(&s.scene_or_prefab));
            if b.projects == projects && b.file == file && (b.source.is_none() || b.is_as(&choice)) && b.files == b.source.as_ref().and_then(files_now) {
                known_nowhere = b.source.is_none();
                if !known_nowhere {
                    return Answer { avatar: avatar.into(), from: b.clone(), found: Found::Same, own: None, says: None, keep: None };
                }
            }
        }
        let t = takes("looked for"); // i18n: not shown (the log)
        let source = if known_nowhere { None } else { self.copies.of(avatar).or_else(|| (self.find)(avatar)) };
        let file = source.as_ref().and_then(|s| stamp(&s.scene_or_prefab));
        let files = source.as_ref().and_then(files_now);
        drop(t);
        let mut from = From { source: source.clone(), file, on: wearing.on.clone(), shapes: wearing.shapes.clone(), menu: choice.menu().clone(), files, projects, came: None, old: false, later: false };
        let (mut says, mut keep) = (None, None);
        let found = match source {
            None => {
                let shown = before.and_then(|b| b.came);
                let look = heard.map(|parts| elsewhere::look(&self.folders, avatar, parts.as_ref(), shown, &cancel));
                let (look, told) = look.unwrap_or((Look::Nothing, None));
                says = told;
                match look {
                    Look::Nothing => if known_nowhere && shown.is_none() { Found::Same } else { Found::Nowhere },
                    Look::Same => {
                        (from.came, from.files) = (shown, before.and_then(|b| b.files));
                        Found::Same
                    }
                    Look::Ready(c, came) => {
                        // (Its pictures in the gallery are of these files, soft or sharp.)
                        from.files = Some(u64::from_le_bytes(came.0[..8].try_into().unwrap_or_default()) ^ u64::from(came.1));
                        from.came = Some(came);
                        Found::Ready(Dressed::new(Arc::from(c), None, choice))
                    }
                }
            }
            // The list of projects was written again, this one is as it was.
            Some(ref s) if before.is_some_and(|b| !b.again() && b.source.as_ref() == Some(s) && b.file == file && b.is_as(&choice) && b.files == files) => Found::Same,
            Some(s) => match (self.load)(&s, &wearing, cancel, &mut |c, parts, what| {
                let dressed = Dressed::new(c, Some(parts), choice.clone());
                from.old = what == Sooner::Before;
                first(if from.old { Found::Before(dressed) } else { Found::First(dressed) });
            }) {
                Ok(loaded) => {
                    // (What it was read from may be other files than before.)
                    (from.files, from.old, keep) = (loaded.files, false, loaded.keep);
                    Found::Ready(Dressed::new(loaded.character, Some(loaded.parts), choice))
                }
                Err(e) => {
                    // (The old one stands there still, whether its file does or not.)
                    from.old |= before.is_some_and(|b| b.old);
                    from.later = orbiters_projects::scene::no_room(&e);
                    Found::Failed(e)
                }
            },
        };
        Answer { avatar: avatar.into(), from, found, own: None, says, keep }
    }
}

/// Of an avatar that does not stand on its feet, how it lies, for the log: its pose, its size or our reading of it (60526).
pub fn lies(e: orbiters_character::measure::Missing) {
    use orbiters_core::app_log::Word;
    let orbiters_character::measure::Missing::NotStanding(l) = e else { return };
    let ([thigh_l, thigh_r], [foot_l, foot_r]) = (l.thighs, l.feet);
    orbiters_core::log_info!(
        "an avatar does not stand: {why}; centimetres above its origin: head {head}, hips {hips}, thighs {thigh_l} and {thigh_r}, feet {foot_l} and {foot_r}, ground {floor}", // i18n: not shown (the log)
        why = Word(l.why), head = l.head, hips = l.hips, thigh_l = thigh_l, thigh_r = thigh_r, foot_l = foot_l, foot_r = foot_r, floor = l.floor,
    );
}

/// What [`for_vr`] says of an avatar that is nobody's of this computer's projects, where nothing is to stand in for it.
pub const NOWHERE: &str = "no project of this computer has it"; // i18n: not shown (the log)

/// Reads the avatar worn for the headset (`overlay::worn`): what would stand on Home, whatever Home's own switch says, and which of its
/// meshes are off and what of it hangs still. For a worker of the caller's; a word of why when there is nothing to wear. `stands_in`: one that has no files here is a plain figure that
/// says so ([`stand_in::character`]).
pub fn for_vr(snap: &Snapshot, avatar: &str, stands_in: bool) -> impl FnOnce(Arc<AtomicBool>) -> anyhow::Result<(Arc<Character>, Looks)> + Send + 'static {
    read_for_vr(avatar.to_string(), wearer(snap), elsewhere::heard(snap, avatar), stands_in)
}

/// [`for_vr`] before the service has said anything: from a project of this computer, which is where it is looked for first anyway.
#[cfg(windows)]
pub fn for_vr_alone(avatar: &str, user: Option<String>) -> impl FnOnce(Arc<AtomicBool>) -> anyhow::Result<(Arc<Character>, Looks)> + Send + 'static {
    read_for_vr(avatar.to_string(), user, None, false)
}

/// Why an avatar could not be read, with a reason the log can say (60364: none was said).
fn said(why: anyhow::Error) -> anyhow::Error {
    if why.is::<orbiters_projects::scene::TooLong>() {
        return fault("it took too long to read", None, why); // i18n: not shown (the log)
    }
    orbiters_core::app_log::readable(why)
}

fn read_for_vr(avatar: String, user: Option<String>, heard: Option<Option<Parts>>, stands_in: bool) -> impl FnOnce(Arc<AtomicBool>) -> anyhow::Result<(Arc<Character>, Looks)> + Send + 'static {
    move |cancel| {
        if let Some(c) = from_file() {
            return Ok((c, Looks::default()));
        }
        let mut answer = Reader::default().read(&avatar, user.as_deref(), None, None, heard.as_ref(), cancel, &mut |_| {});
        // (Kept, it is read at once the next time, by the window too.)
        if let Some(keep) = answer.keep.take() {
            keep.write().map_err(|e| log_info!("the avatar in the headset: it could not be kept: {why}", why = e.root_cause().to_string())).ok(); // i18n: not shown (the log)
        }
        match answer.found {
            Found::Ready(d) => {
                let looks = d.choice.looks(&d.parts);
                Ok((d.character, looks))
            }
            // (60690: the person had no body at all.)
            Found::Failed(why) if stands_in && why.is::<orbiters_projects::character::Gone>() => {
                log_info!("the avatar in the headset is no longer in its project's scene: a plain figure stands in for it"); // i18n: not shown (the log)
                Ok((stand_in::character(), Looks::default()))
            }
            // (With its own reason: "it could not be read" was all three people's reports said, 60213.)
            Found::Failed(why) => Err(said(why)),
            Found::Nowhere if stands_in => {
                log_info!("the avatar in the headset has no files here: a plain figure stands in for it"); // i18n: not shown (the log)
                Ok((stand_in::character(), Looks::default()))
            }
            Found::Nowhere | Found::Same | Found::First(..) | Found::Before(..) => Err(fault(NOWHERE, None, NOWHERE)),
        }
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
    /// What stands there goes as soon as there is something to say of the avatar worn, which no project here has.
    leaves: bool,
    /// The avatar worn has no files on any computer: a plain figure that says so stands there for it ([`stand_in`]), and `has` is none.
    blank: bool,
    link: Option<Link>,
    /// One read since before Home was there (a test's; else [`ahead::taken`]).
    soon: Option<ahead::Soon>,
    /// A worker is on its way for this avatar; it is told to stop here.
    working: Option<(String, Stop)>,
    looked: Option<Instant>,
    /// This computer's projects are being looked for.
    pub looking: bool,
    asleep: bool,
    /// Since when the window has had no room for it.
    crowded: Option<Instant>,
    /// The animation it plays, once one was given to it.
    playing: Option<String>,
    /// Out on the desktop, or not.
    out: out::Out,
    /// Those that stand there from one frame to the next, and the one just pressed on Home, before the service has heard of it.
    at_hand: at_hand::AtHand,
    pressed: Option<(String, Instant)>,
    /// Drawn with shapes in the character's place (the screenshot review).
    stand_in: Option<fn(&egui::Painter, Lane)>,
    wait: wait::Wait,
    early: early::Early,
    /// Given its character by hand (the same, or a developer's file): nobody's avatar is followed.
    given: Option<Arc<Character>>,
    looked_for_file: bool,
    /// The one given is that file's, which is read again after a game.
    by_file: bool,
    /// The gallery's pictures, while it is open.
    stills: Option<stills::Stills>,
    own: own::Own,
    /// A game runs.
    plays: bool,
    /// So its picture stands there.
    rests: bool,
    standing: Option<Standing>,
    /// The picture of another one that was put on, until it is known whether there is one; and the one that stood there before it.
    arriving: Option<Standing>,
    before: Option<Standing>,
    /// A copy chosen for an avatar (none: found by the upload again), for the next worker to keep.
    chosen: Option<(String, Option<Source>)>,
    /// The avatar worn could not be read.
    unreadable: bool,
    /// How often in a row it could not be read though it is read again ([`From::again`]), and why the last time.
    fails: (u32, String),
    /// Since when it is being read.
    since: Option<Instant>,
    /// Since when this avatar is to stand there.
    worn: Option<Instant>,
    /// What was there of it from another computer when it was looked at last.
    heard: Option<Option<Parts>>,
    asks: Asks,
    /// The parts of the one that stands there, and what is switched on and off of them.
    parts: Vec<Part>,
    choice: Choice,
    /// Its shapes, while somebody sets them.
    sliders: sliders::Sliders,
    /// Its own menu, while somebody looks at it.
    menu: menu::Menu,
    /// What was switched on, and how its menu was set, when a worker was sent last; and when that was.
    reading: (BTreeSet<String>, choice::Menu),
    sent: Option<Instant>,
    /// What the screenshot review stages: whether a game runs, and what is said.
    game: Option<bool>,
    says: Option<Said>,
    staged: Option<Vec<(Swing, usize)>>,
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

/// Reads one that was kept and puts it on the graphics card, for a pointer that rests on it. One that was never read takes seconds: that
/// waits until it is pressed.
fn made_ready(reader: &Reader, avatar: &str, user: Option<&str>, maker: view::Maker, stop: &Arc<AtomicBool>) -> Option<(at_hand::Known, view::Body)> {
    let choice = reader.choices.of(avatar).unwrap_or_default();
    let source = reader.copies.of(avatar).or_else(|| (reader.find)(avatar))?;
    (reader.files)(&source, &reader.wearing(avatar, user, &choice))?;
    let answer = reader.read(avatar, user, Some(choice), None, None, stop.clone(), &mut |_| {});
    let Found::Ready(Dressed { character, parts, choice }) = answer.found else { return None };
    let body = maker.body(avatar.into(), &character, stop)?;
    if let Some(Err(e)) = answer.keep.map(character::Keep::write) {
        log_info!("home character: the avatar could not be kept: {why}", why = e.root_cause().to_string()); // i18n: not shown (the log)
    }
    Some((at_hand::Known { from: answer.from, parts, choice }, body))
}

impl Host {
    /// This one was pressed on Home, then: it is shown from now on, whatever the service knows of it. None: what the service says.
    pub fn press(&mut self, pressed: Option<(String, Instant)>) {
        self.pressed = pressed.filter(|p| orbiters_core::contracts::avatar_gun::is_avatar_id(&p.0));
    }

    fn to_show(&self, snap: &Snapshot) -> Option<String> {
        let pressed = self.pressed.as_ref().filter(|_| shows(snap)).map(|p| p.0.clone());
        pressed.or_else(|| wanted(snap).map(str::to_string))
    }

    /// The pointer rests on this avatar's card, once a frame: it is made ready beside the one that stands there. None: on no card.
    pub fn look_ahead(&mut self, ctx: &egui::Context, snap: &Snapshot, avatar: Option<&str>) {
        let free = !self.rests && self.given.is_none() && self.stand_in.is_none() && self.view.is_drawn() && shows(snap) && !view::is_sparing(ctx);
        let Some(avatar) = avatar.filter(|a| free && self.avatar.as_deref() != Some(*a)) else { return self.at_hand.wants_none() };
        if self.working.is_some() && self.from.is_none() {
            return;
        }
        let reader = self.reader.get_or_insert_with(Reader::default).clone();
        let (view, early) = (&mut self.view, &mut self.early);
        self.at_hand.wants(avatar, || {
            let (maker, user, avatar) = (view.maker(ctx)?, wearer(snap), avatar.to_string());
            early.stop();
            let ctx = ctx.clone();
            Some(move |stop: &Arc<AtomicBool>| {
                let made = made_ready(&reader, &avatar, user.as_deref(), maker, stop);
                ctx.request_repaint();
                made
            })
        });
    }

    /// Another is to stand there: what is known of this one is kept, for when it is back.
    fn note(&mut self) {
        if let (Some(has), Some(from)) = (self.has.as_ref().filter(|h| self.avatar.as_ref() == Some(*h)), &self.from) {
            self.at_hand.note(has, at_hand::Known { from: from.clone(), parts: self.parts.clone(), choice: self.choice.clone() });
        }
    }

    /// The avatar stands on the page still, or is at hand: it stands there from this frame on, and nothing is read for it.
    fn at_once(&mut self, avatar: &str) {
        let stands = self.view.wears() == Some(avatar);
        let known = if stands {
            let Some(known) = self.at_hand.known(avatar).cloned() else { return };
            self.view.keeps();
            self.wait.stays();
            known
        } else {
            let Some((known, body)) = self.at_hand.take(avatar) else { return };
            self.view.put_on(body);
            self.at_hand.hang(self.view.taken_off());
            self.wait.was_ready();
            known
        };
        self.has = Some(avatar.into());
        self.blank = false;
        self.reading = (known.choice.on().clone(), known.choice.menu().clone());
        (self.from, self.parts, self.choice) = (Some(known.from), known.parts, known.choice);
        self.looks();
        // (It may have been saved since: looked at at once, and it stands there meanwhile.)
        (self.looked, self.since, self.unreadable, self.fails) = (None, None, false, Default::default());
    }

    /// What is at hand goes after a while.
    fn gives_back(&mut self, ctx: &egui::Context) {
        match self.at_hand.left() {
            Some(left) if left.is_zero() => drop(self.at_hand.clear()),
            Some(left) => ctx.request_repaint_after(left),
            None => {}
        }
    }

    /// No project here has the avatar pressed or worn, and the one before it stands there until there is something to say: a page shows the
    /// new one's picture in its place.
    pub fn stands_for_another(&self) -> bool {
        self.leaves && self.has.is_some() && !self.rests
    }

    /// Home is in front, once a frame: another avatar worn is read, a project saved again is read again, and what came is shown.
    /// `choose` keeps the animation it opened with, when that is another than the one saved.
    pub fn follow(&mut self, ctx: &egui::Context, snap: &Snapshot, choose: impl FnOnce(&'static str)) {
        if self.stand_in.is_some() {
            return;
        }
        if self.rest(ctx, snap) {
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
                self.by_file = true;
                self.give(ctx, c, opening(&snap.settings.home, 0));
                return;
            }
        }
        let mut choose = Some(choose);
        self.take(ctx, snap, &mut choose);
        self.bends();
        self.wait.look(self.view.came(), self.view.is_drawn(), self.view.is_quick());
        self.at_hand.take_in();
        self.gives_back(ctx);
        let want = self.to_show(snap);
        if want != self.avatar {
            self.note();
            self.working = None;
            self.avatar = want.clone();
            (self.from, self.unreadable, self.since, self.worn) = (None, false, None, None);
            self.wait.ends();
            if self.has.is_some() && want.is_some() {
                self.wait.asked(self.view.came(), self.pressed.as_ref().map_or_else(Instant::now, |p| p.1));
            }
            self.leaves = false;
            if want.is_none() {
                self.let_go();
                self.at_hand.clear();
            }
        }
        let Some(avatar) = want else { return self.asks.none() };
        if self.from.is_none() && self.working.is_none() {
            self.at_once(&avatar);
        }
        // (One that VRChat has not said yes to is asked of no other computer.)
        let sure = self.pressed.is_none() && crate::parts::public_avatars::pressed(snap).is_none();
        let worn = *self.worn.get_or_insert_with(Instant::now);
        match &self.from {
            Some(f) if f.source.is_none() && !sure => self.worn = None,
            Some(f) if f.source.is_none() => self.asks.turn(ctx, snap, &avatar, worn),
            Some(_) => self.asks.none(),
            // (Being read: what was asked for stands.)
            None => {}
        }
        // (Nor while another computer is asked, and answers in a moment.)
        let nowhere = self.from.as_ref().is_some_and(|f| f.source.is_none() && f.came.is_none()) && (self.leaves || self.has.is_none());
        if nowhere && sure && !self.asks.is_open() && (self.leaves || !self.blank || self.view.is_empty()) {
            self.stands_in(ctx, snap, &mut choose);
        }
        // (Something was switched on that is not read yet, or its shapes were set and nobody is at them any more.)
        let (wants, set) = (self.wants() || self.is_told(), self.is_set());
        if wants && self.from.is_some() && (self.reading.0 != *self.choice.on() || self.reading.1 != *self.choice.menu()) {
            self.working = None;
        }
        if self.working.is_some() {
            self.early.stop();
            return;
        }
        if self.view.is_drawn() {
            let reader = self.reader.get_or_insert_with(Reader::default).clone();
            self.early.turn(&avatar, self.spares(ctx), Instant::now(), || early::work(reader, snap.vrchat_login.user.as_ref().map(|u| u.id.clone()), avatar.clone()));
        }
        // (Under way since the pointer rested on it.)
        if self.from.is_none() && self.at_hand.is_coming(&avatar) {
            self.since.get_or_insert_with(Instant::now);
            return;
        }
        // Seen again after it let everything go: read once more, from what the reader kept of it.
        if self.has.is_some() && self.view.is_empty() {
            self.from = None;
        }
        let look = self.from.is_some();
        let heard = elsewhere::heard(snap, &avatar);
        let news = heard != self.heard && self.from.as_ref().is_some_and(|f| f.source.is_none());
        // (Read again and again in vain, it is tried less often: that is work.)
        let pause = LOOK_EVERY * (1 << self.fails.0.saturating_sub(1).min(3));
        if look && !news && !wants && !set && self.looked.is_some_and(|at| at.elapsed() < pause) {
            return;
        }
        self.looked = Some(Instant::now());
        self.since.get_or_insert_with(Instant::now);
        // (Under way since before this page was there.)
        if let Some(soon) = self.soon.take().or_else(ahead::taken).filter(|s| !look && self.reader.is_none() && s.avatar == avatar) {
            self.wait.began(self.view.came(), soon.began);
            (self.reader, self.link, self.heard) = (Some(soon.reader), Some(soon.link), soon.heard);
            self.working = Some((avatar, soon.stop));
            self.view.warm(ctx);
            let _ = soon.wake.set(ctx.clone());
            ctx.request_repaint();
            return;
        }
        if !look {
            self.wait.begins(self.view.came());
            self.fails = Default::default();
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let errand = Errand {
            reader: self.reader.get_or_insert_with(Reader::default).clone(),
            avatar: avatar.clone(),
            before: self.from.clone(),
            heard: heard.clone(),
            user: wearer(snap),
            // (While its shapes are being set the graphics card shows them: for those alone nothing is read.)
            choice: self.stands(&avatar).then(|| match &self.from {
                Some(f) if self.sliders.is_open() && !self.wants() && !set => self.choice.with_shapes(&f.shapes),
                _ => self.choice.clone(),
            }),
            known: self.own.known,
            chosen: self.chosen.take(),
            cancel: cancel.clone(),
            tx: self.link.get_or_insert_with(channel).0.clone(),
            wake: Arc::new(ctx.clone().into()),
        };
        self.heard = heard;
        self.reading = (self.choice.on().clone(), self.choice.menu().clone());
        self.sent = Some(Instant::now());
        let spawned = std::thread::Builder::new().name("home-character".into()).spawn(move || errand.run());
        if spawned.is_ok() && !look {
            self.view.warm(ctx);
        }
        if spawned.is_ok() {
            self.working = Some((avatar, Stop(cancel)));
        }
    }

    /// What the workers found.
    fn take(&mut self, ctx: &egui::Context, snap: &Snapshot, choose: &mut Option<impl FnOnce(&'static str)>) {
        self.at_hand.hang(self.view.taken_off());
        let answers: Vec<Answer> = self.link.as_ref().map(|(_, rx)| rx.try_iter().collect()).unwrap_or_default();
        for answer in answers {
            let before = matches!(answer.found, Found::Before(_));
            if let Found::First(dressed) | Found::Before(dressed) = answer.found {
                // (Not when another was put on since, or this one is read anew.)
                if self.avatar.as_deref() == Some(answer.avatar.as_str()) && self.working.as_ref().is_some_and(|w| w.0 == answer.avatar) && self.from.is_none() {
                    (self.leaves, self.unreadable, self.since) = (false, false, None);
                    let character = self.dress(&answer.avatar, dressed);
                    self.view.names(&answer.avatar);
                    // (Of one read by another version not only the pictures are others: the next one takes its place.)
                    if before {
                        self.view.set_old(ctx, character);
                    } else {
                        self.view.set_quick(ctx, character);
                    }
                    self.comes(answer.avatar, snap, choose);
                }
                continue;
            }
            if self.working.as_ref().is_some_and(|w| w.0 == answer.avatar) {
                self.working = None;
            }
            if let Some(says) = answer.says {
                self.asks.say(says);
            }
            if let Some((folder, found)) = answer.own.filter(|_| !self.own.known) {
                self.own.found(folder, found);
                self.view.set_extras(self.own.extras());
            }
            // One asked for before another was worn.
            if self.avatar.as_deref() != Some(answer.avatar.as_str()) {
                continue;
            }
            let (looked_again, old, again) = (self.from.is_some(), answer.from.old, answer.from.again());
            self.from = Some(answer.from);
            self.since = None;
            match answer.found {
                Found::Same | Found::First(..) | Found::Before(..) => {}
                // (The one before it stands on while it is not known whether another computer has this one: Home's columns stay.)
                Found::Nowhere => self.leaves = self.has.is_some(),
                Found::Failed(why) => {
                    let error = said(why);
                    let why = format!("{error:#}");
                    if !again || why != self.fails.1 {
                        log_info!("home character: the avatar worn is not shown: {why:#}", why = error); // i18n: not shown (the log)
                    }
                    // Caught while Unity was writing it: the one shown stays, and it is looked at again. (So does the one of another version.)
                    if !old && !looked_again {
                        self.unreadable = true;
                        self.let_go();
                    }
                    if again {
                        // (The pause begins now: it may have been read for long.)
                        (self.fails, self.looked) = ((self.fails.0 + 1, why), Some(Instant::now()));
                    }
                }
                Found::Ready(dressed) => {
                    self.leaves = false;
                    let character = self.dress(&answer.avatar, dressed);
                    (self.unreadable, self.fails) = (false, Default::default());
                    if !character.left_out.is_empty() {
                        let kinds = character::kinds(&character.left_out).join("; ");
                        log_info!("home character: {count} things of the avatar are not shown: {kinds}", count = character.left_out.len(), kinds = kinds); // i18n: not shown (the log)
                    }
                    let off = self.parts.iter().filter(|p| !p.worn).count();
                    if off > 0 {
                        log_info!("home character: {off} parts of the avatar are off to begin with", off = off); // i18n: not shown (the log)
                    }
                    self.view.names(&answer.avatar);
                    self.view.complete(ctx, character);
                    self.comes(answer.avatar, snap, choose);
                }
            }
        }
    }

    /// The one worn has no files on any computer of theirs: a plain figure that says so takes its place, and that of the one before it.
    fn stands_in(&mut self, ctx: &egui::Context, snap: &Snapshot, choose: &mut Option<impl FnOnce(&'static str)>) {
        (self.has, self.leaves, self.blank) = (None, false, true);
        self.parts.clear();
        self.view.set_looks(Looks::default());
        self.view.names(orbiters_character::made_up::armature::ID);
        self.view.set_character(ctx, Some(stand_in::character()));
        if self.playing.is_none() {
            self.plays_something(snap, choose);
        }
    }

    /// What stands there only says that the avatar worn has no files here.
    pub fn is_blank(&self) -> bool {
        self.blank
    }

    /// An avatar put on comes in; the same one saved again goes on as it was, and so does another that takes its place: the place is not
    /// empty for the time it takes to walk in.
    fn comes(&mut self, avatar: String, snap: &Snapshot, choose: &mut Option<impl FnOnce(&'static str)>) {
        if self.has.as_deref() == Some(avatar.as_str()) {
            return;
        }
        self.has = Some(avatar);
        self.blank = false;
        if self.view.is_drawn() && self.playing.is_some() {
            return;
        }
        self.plays_something(snap, choose);
    }

    /// The animation it opens with.
    fn plays_something(&mut self, snap: &Snapshot, choose: &mut Option<impl FnOnce(&'static str)>) {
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

    /// A game runs, or the headset wears it: the character becomes its own picture, and everything else of it goes; nothing is read until the game ends.
    fn rest(&mut self, ctx: &egui::Context, snap: &Snapshot) -> bool {
        self.plays = self.game.unwrap_or(snap.vrchat.running) || is_told_a_game_runs(ctx);
        // (The person may want to see it all the same beside a game; what the headset wears is read once.)
        let rests = snap.steamvr.avatar_worn || (self.plays && !snap.settings.home.force_show);
        if let Some(s) = &mut self.standing {
            s.take(ctx);
        }
        if std::mem::replace(&mut self.rests, rests) && !rests {
            log_info!("home character: the game is over, it comes back"); // i18n: not shown (the log)
        }
        if !rests {
            // The picture stays until the character stands in its place again.
            let (worn, drawn) = (self.given.is_none() && self.avatar != self.to_show(snap), self.view.is_drawn());
            (self.arriving, self.before) = (None, None);
            let nowhere = self.from.is_some() && self.has.is_none();
            let _ = self.standing.take_if(|_| worn || drawn || nowhere || self.view.failed().is_some());
            return false;
        }
        // (Nothing is asked of another computer while a game runs here.)
        self.asks.none();
        self.sliders.close();
        self.menu.close();
        self.early.stop();
        self.worn = None;
        let avatar = match &self.given {
            Some(c) => Some(c.avatar_id.clone()),
            None if self.by_file => self.standing.as_ref().map(|s| s.avatar.clone()),
            None => self.to_show(snap),
        };
        if self.given.is_none() && !self.by_file && avatar != self.avatar {
            // Another was put on in the game.
            (self.avatar, self.from, self.unreadable, self.since) = (avatar.clone(), None, false, None);
            self.let_go();
        }
        self.working = None;
        // (The one before it stood there still: its picture is not this one's.)
        if self.given.is_none() && !self.by_file && self.has != avatar {
            self.let_go();
        }
        self.at_hand.clear();
        let at_once = view::is_at_once(ctx);
        let tall = self.view.tall();
        match (avatar, self.view.give_up()) {
            (Some(a), Some(parts)) if self.has.is_some() => {
                log_info!("home character: a game runs, its picture stands there instead"); // i18n: not shown (the log)
                self.stills = None;
                self.standing = Some(Standing::of(ctx, &a, parts, tall.unwrap_or(600.0), at_once));
            }
            (Some(a), _) if self.standing.as_ref().is_none_or(|s| s.avatar != a) => self.stands_as(ctx, &a, at_once),
            (None, _) => (self.standing, self.arriving, self.before) = (None, None, None),
            _ => self.arriving = None,
        }
        if let Some(s) = &mut self.standing {
            s.take(ctx);
        }
        if self.by_file {
            (self.given, self.looked_for_file) = (None, false);
        }
        true
    }

    /// Another one's picture is to stand there: the one before it does until it is known whether there is one, and is kept, to be back at
    /// once.
    fn stands_as(&mut self, ctx: &egui::Context, avatar: &str, at_once: bool) {
        if self.before.as_ref().is_some_and(|b| b.avatar == avatar) {
            std::mem::swap(&mut self.standing, &mut self.before);
            self.arriving = None;
            return;
        }
        if self.arriving.as_ref().is_none_or(|a| a.avatar != avatar) {
            self.arriving = Some(Standing::kept(ctx, avatar, at_once));
        }
        if let Some(mut a) = self.arriving.take() {
            a.take(ctx);
            if a.coming() && self.stands_still() {
                self.arriving = Some(a);
            } else {
                self.before = self.standing.replace(a).filter(Standing::there);
            }
        }
    }

    /// No other avatar is read ahead: on a battery, or beside a game (it may stand there all the same).
    fn spares(&self, ctx: &egui::Context) -> bool {
        self.plays || view::is_sparing(ctx)
    }

    /// A game runs, whether it rests meanwhile or not.
    pub fn plays(&self) -> bool {
        self.plays
    }

    /// What there is to say of the avatar worn.
    pub fn said(&self) -> Said {
        if let Some(said) = self.says {
            said
        } else if self.stand_in.is_some() {
            Said::Nothing
        } else if self.rests {
            if self.avatar.is_some() || self.given.is_some() || self.by_file { Said::Resting } else { Said::Nothing }
        } else if self.avatar.is_none() || (self.view.is_drawn() && !self.blank) {
            Said::Nothing
        } else if self.unreadable || self.view.failed().is_some() {
            Said::Unreadable
        } else if self.from.is_some() && self.has.is_none() {
            self.asks.line().map_or(if self.looking { Said::Looking } else { Said::Nowhere }, |line| line.map_or(Said::Nothing, Said::Elsewhere))
        } else if self.since.is_some_and(|s| s.elapsed() > WAITS_FOR) {
            Said::Reading
        } else {
            Said::Nothing
        }
    }

    /// The avatar worn, while no project known here has it.
    pub fn nowhere(&self) -> Option<&str> {
        let free = !self.rests && self.stand_in.is_none() && self.given.is_none() && self.says.is_none();
        self.avatar.as_deref().filter(|_| free && self.from.as_ref().is_some_and(|f| f.source.is_none()))
    }

    /// The projects were looked for again: the avatar is, at the next frame.
    pub fn look_now(&mut self) {
        self.looked = None;
    }

    /// What the computers' link is to be told, once a frame.
    pub fn asks(&mut self) -> Vec<orbiters_avatar_link::Command> {
        self.asks.take()
    }

    /// Stands this copy on Home for `avatar` from now on; none: the one found by its upload.
    pub fn choose_copy(&mut self, avatar: &str, copy: Option<Source>) {
        if self.avatar.as_deref() != Some(avatar) {
            // (Not the one that stands there: nothing is read for it.)
            let (copies, avatar) = (self.reader.get_or_insert_with(Reader::default).copies.clone(), avatar.to_string());
            orbiters_core::threads::start("home-character-keep", move || copies.choose(&avatar, copy));
        } else {
            self.at_hand.forget(avatar);
            self.chosen = Some((avatar.into(), copy));
            (self.working, self.from, self.looked, self.unreadable, self.since) = (None, None, None, false, None);
        }
    }

    /// Whether a copy was chosen by hand for this avatar.
    pub fn is_chosen(&self, avatar: &str) -> bool {
        match &self.chosen {
            Some((a, copy)) if a == avatar => copy.is_some(),
            _ => self.reader.as_ref().is_some_and(|r| r.copies.has(avatar)),
        }
    }

    /// Where the one that stands there was read from.
    pub fn source(&self) -> Option<&Source> {
        self.from.as_ref()?.source.as_ref()
    }

    /// The parts of this one, some of them switched on or off.
    fn dress(&mut self, avatar: &str, Dressed { character, parts, choice }: Dressed) -> Arc<Character> {
        // (What was pressed while it was read counts.)
        if !self.stands(avatar) {
            self.choice = choice;
        }
        self.parts = parts;
        self.looks();
        character
    }

    /// It stands there as it was chosen.
    fn looks(&mut self) {
        let told = self.from.as_ref().is_some_and(|f| f.source.is_some() && f.menu != *self.choice.menu());
        if !told {
            return self.view.set_looks(self.choice.looks(&self.parts));
        }
        // (What its menu was set to since it was read: of what is there already it is shown at once.)
        let puts = self.menu.puts(&|param| self.choice.param(param));
        let mut parts = self.parts.clone();
        parts.iter_mut().for_each(|p| p.worn = puts.get(p.key.as_str()).copied().unwrap_or(p.worn));
        self.view.set_looks(self.choice.looks(&parts));
    }

    /// It stands there, and its parts are known.
    fn stands(&self, avatar: &str) -> bool {
        self.has.as_deref() == Some(avatar) && !self.parts.is_empty()
    }

    /// A part was switched on that is not there, and was not looked for since.
    fn wants(&self) -> bool {
        let read = self.from.as_ref().map(|f| &f.on);
        self.has.is_some() && self.parts.iter().any(|p| p.is == Is::Named && self.choice.shows(p) && read.is_some_and(|on| !on.contains(&p.key)))
    }

    /// Its own menu is set to something it was not read with, and nobody holds a slider of it. (One of another computer has no menu here.)
    fn is_told(&self) -> bool {
        self.has.is_some() && self.has == self.avatar && !self.menu.is_held() && self.from.as_ref().is_some_and(|f| f.source.is_some() && f.menu != *self.choice.menu())
    }

    /// Something that was switched is on its way to the avatar, and takes long enough to say so.
    pub fn follows(&self) -> Option<Duration> {
        let under_way = self.working.is_some() && self.from.as_ref().is_some_and(|f| f.source.is_some() && (self.wants() || f.menu != *self.choice.menu()));
        self.sent.filter(|_| under_way).map(|s| s.elapsed())
    }

    /// The avatar's parts one can switch on and off, and those that could not be read.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
    pub fn is_on(&self, part: &Part) -> bool {
        self.choice.shows(part)
    }
    /// Something is not as in the game.
    pub fn is_changed(&self) -> bool {
        self.choice.changes(&self.parts)
    }

    /// Shows this part of the avatar, or does not, from now on; none: all of them are as in the game again.
    pub fn switch(&mut self, part: Option<&Part>, on: bool) {
        match part {
            Some(p) => self.choice.switch(p, on),
            None => {
                self.choice = Choice::default();
                self.sliders.stir();
                self.stills = None;
            }
        }
        self.looks();
        self.keep_choice();
    }

    /// What of it swings by itself, and how many of each; nothing while it is made.
    pub fn swings(&self) -> Vec<(Swing, usize)> {
        self.staged.clone().unwrap_or_else(|| self.view.swings())
    }
    pub fn is_still(&self, what: Swing) -> bool {
        self.choice.still().contains(&what)
    }
    /// These swing from now on, or hang as they were posed.
    pub fn hold_still(&mut self, what: &[Swing], still: bool) {
        what.iter().for_each(|w| self.choice.hold_still(*w, still));
        self.stills = None;
        self.looks();
        self.keep_choice();
    }

    /// Its own menu is looked at, or no longer: it is read from its project then.
    pub fn look_at_menu(&mut self, ctx: &egui::Context, snap: &Snapshot, look: bool) {
        if !look {
            return self.leave_menu();
        }
        self.menu.take();
        let (Some(avatar), Some(from)) = (self.has.clone().filter(|a| self.given.is_some() || self.avatar.as_ref() == Some(a)), &self.from) else { return };
        if self.menu.is_of(&avatar, from.file) {
            return;
        }
        let reader = self.reader.get_or_insert_with(Reader::default);
        // (As it is in the game: what is chosen here lies over that.)
        let read = from.source.clone().map(|source| {
            let (wearing, menu) = (reader.wearing(&avatar, wearer(snap).as_deref(), &self.choice.without_menu()), reader.menu.clone());
            Box::new(move |cancel| menu(&source, &wearing, cancel)) as menu::Read
        });
        self.menu.open(ctx, &avatar, from.file, read);
    }

    pub fn leave_menu(&mut self) {
        if self.menu.is_open() {
            self.let_go_of_menu();
            self.menu.close();
        }
    }

    /// What there is to say of its own menu.
    pub fn menu(&self) -> menu::Shown<'_> {
        self.menu.shown()
    }

    /// What a parameter of it is, and whether that is not as in the game.
    pub fn param(&self, item: &menu::Item) -> (f32, bool) {
        let set = self.choice.param(&item.param);
        (set.unwrap_or(item.own), set.is_some())
    }

    /// That is so from now on; none: as in the game. `held`: its slider is still held.
    pub fn set_param(&mut self, item: &menu::Item, to: Option<f32>, held: bool) {
        // (What is as in the game is no choice.)
        let choice = |to: f32, own: f32| Some(to).filter(|v| (v - own).abs() > 0.004);
        let to = to.unwrap_or(item.own);
        for b in item.brings(to) {
            self.choice.set_param(&b.param, choice(b.to, b.own));
        }
        self.choice.set_param(&item.param, choice(to, item.own));
        self.menu.hold(held);
        self.stills = None;
        self.looks();
        if !held {
            self.keep_choice();
        }
    }

    /// The slider of its menu that was held is let go of.
    pub fn let_go_of_menu(&mut self) {
        if self.menu.is_held() {
            self.menu.hold(false);
            self.keep_choice();
        }
    }

    fn keep_choice(&mut self) {
        let Some(avatar) = self.has.clone().filter(|_| self.given.is_none()) else { return };
        let (kept, choice) = (self.reader.get_or_insert_with(Reader::default).choices.clone(), Some(self.choice.clone()).filter(|c| !c.is_empty()));
        let turn = kept.turn();
        orbiters_core::threads::start("home-character-keep", move || kept.choose_in(turn, &avatar, choice));
    }

    /// Its shapes are looked at, or no longer: they are read from its project then, and let go of after that.
    pub fn look_at_shapes(&mut self, ctx: &egui::Context, snap: &Snapshot, look: bool) {
        if !look {
            return self.leave_shapes();
        }
        // (Whether it is of a project here is known once it was looked for.)
        let (Some(avatar), Some(from)) = (self.has.clone().filter(|a| self.given.is_some() || self.avatar.as_ref() == Some(a)), &self.from) else { return };
        if self.sliders.are_of(&avatar, from.files) {
            return;
        }
        let reader = self.reader.get_or_insert_with(Reader::default);
        let read = from.source.clone().map(|source| {
            let (wearing, shapes) = (reader.wearing(&avatar, wearer(snap).as_deref(), &self.choice), reader.shapes.clone());
            Box::new(move |cancel| shapes(&source, &wearing, cancel)) as sliders::Read
        });
        self.sliders.open(ctx, &avatar, from.files, read);
    }

    /// Nobody looks at its shapes any more: what was read of them goes.
    pub fn leave_shapes(&mut self) {
        if self.sliders.is_open() {
            self.let_go_of_shape();
            self.sliders.close();
        }
    }

    /// What there is to say of its shapes.
    pub fn shapes(&self) -> sliders::Shown<'_> {
        self.sliders.shown()
    }
    /// The graphics card shows no slider that moves: the avatar follows once it is let go of.
    pub fn shapes_follow_later(&self) -> bool {
        self.sliders.is_refused()
    }

    /// How much of a row's shape is wanted, 0 to 1, and whether that is not as in the game.
    pub fn shape(&self, row: &sliders::Row) -> (f32, bool) {
        let set = self.sliders.moves(row).next().and_then(|(part, name)| self.choice.shape(part, name));
        (set.unwrap_or(row.own), set.is_some())
    }

    /// So much of this row's shape from now on; none: as in the game. `held`: the slider is still held, and nothing is kept yet.
    pub fn set_shape(&mut self, at: usize, to: Option<f32>, held: bool) {
        let sliders::Shown::There(rows) = self.sliders.shown() else { return };
        let Some(row) = rows.get(at) else { return };
        let percent = |x: f32| (x.clamp(0.0, 1.0) * 100.0).round() as u8;
        // (What is as in the game is no choice.)
        let to = to.map(percent).filter(|p| f32::from(*p) != (row.own * 100.0).round());
        for (part, name) in self.sliders.moves(row) {
            self.choice.set_shape(part, name, to);
        }
        self.sliders.stir();
        self.sliders.hold(held.then_some(at));
        // (Its gallery's pictures are made of what stands there.)
        self.stills = None;
        if !held {
            self.keep_choice();
        }
    }

    /// The one held is let go of.
    pub fn let_go_of_shape(&mut self) {
        if self.sliders.is_held() {
            self.sliders.hold(None);
            self.keep_choice();
        }
    }

    /// The shapes somebody sets go on the avatar that stands there, once a frame.
    fn bends(&mut self) {
        let (choice, parts) = (&self.choice, &self.parts);
        let read = self.from.as_ref().map(|f| &f.shapes);
        let stands = |part: &str, name: &str| choice::shape(read?, part, name);
        self.sliders.turn(&mut self.view, &|part, name| choice.shape(part, name), &stands, &|part| parts.iter().find(|p| p.key == part)?.mesh());
    }

    /// Its shapes are not what it was read with.
    fn is_other(&self) -> bool {
        self.from.as_ref().is_some_and(|f| f.source.is_some() && f.shapes != *self.choice.shapes())
    }

    /// The same, and nobody is at them any more, or the graphics card does not show them: it is read with them, and kept so.
    fn is_set(&self) -> bool {
        self.has.is_some() && self.has == self.avatar && self.is_other() && !self.sliders.is_held() && (!self.sliders.is_open() || self.sliders.is_refused())
    }

    /// This one is pointed at in the list: it is lit on the avatar.
    pub fn point_at(&mut self, part: Option<&Part>) {
        self.view.point_at(part.and_then(Part::mesh));
    }

    /// [`View::face`].
    pub fn face(&self, ctx: &egui::Context) -> Option<(egui::Pos2, f32)> {
        self.view.face(ctx)
    }

    /// Plays an animation from its beginning, and stays with it.
    pub fn play(&mut self, id: &str) {
        self.playing = Some(id.to_string());
        self.view.play(id);
    }

    /// What the person drew for it, who it holds, and what comes out of its hat.
    pub fn own(&self) -> &own::Own {
        &self.own
    }

    /// It draws this on the glass, at once; nothing: what it draws by itself.
    pub fn draw(&mut self, strokes: own::Strokes) {
        self.own.draw(strokes);
        self.show_own();
    }

    /// It has the model of this file there, as soon as that is read.
    pub fn bring(&mut self, ctx: &egui::Context, whose: own::Whose, path: PathBuf) {
        self.own.bring(ctx, whose, path);
    }

    /// What was brought is there, once a frame.
    pub fn take_own(&mut self) {
        if self.own.take() {
            self.show_own();
        }
    }

    /// It has there again what it has by itself.
    pub fn take_out(&mut self, whose: own::Whose) {
        self.own.take_out(whose);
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
        // (Its whole pictures are on their way: those of the gallery are kept.)
        // (Nor of one whose shapes were just set: it is read with them first.)
        let Some(avatar) = self.has.as_deref().filter(|_| !self.view.is_quick() && !self.is_other() && !self.is_told()) else { return };
        // (One given by hand has no files: what it is made of stands for them.)
        let made_of = |c: &Arc<Character>| c.meshes.iter().map(|m| m.positions.len() as u64).sum::<u64>();
        let files = self.from.as_ref().and_then(|f| f.files).or_else(|| self.given.as_ref().map(made_of)).unwrap_or(0);
        // (With other clothes it is another picture, and with others that start off.)
        let hidden = self.choice.hidden(&self.parts).into_iter().map(u8::from);
        let shapes = self.from.as_ref().filter(|f| !f.shapes.is_empty() || !f.menu.is_empty()).map(|f| format!("{:?}{:?}", f.shapes, f.menu)).unwrap_or_default(); // i18n: not shown (a mark)
        let files = self.choice.marks().into_iter().chain(hidden).chain(shapes.into_bytes()).fold(files, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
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

    /// The avatar worn, or what stands in for it.
    fn stands_there(&self) -> bool {
        self.has.is_some() || self.blank
    }

    /// It stands there: Home makes room for it.
    pub fn ready(&self) -> bool {
        self.stand_in.is_some() || self.stands_still() || (!self.rests && self.stands_there() && self.view.ready())
    }

    /// Its picture stands in its place: nothing of it can be played or touched.
    pub fn stands_still(&self) -> bool {
        self.standing.as_ref().is_some_and(Standing::there)
    }

    /// The avatar worn is being read or made: it will stand there soon.
    pub fn preparing(&self) -> bool {
        !self.rests && !self.ready() && self.view.failed().is_none() && (self.has.is_some() || (self.from.is_none() && (self.working.is_some() || self.avatar.as_ref().is_some_and(|a| self.at_hand.is_coming(a)))))
    }

    pub fn show(&mut self, ui: &mut egui::Ui, page: egui::Rect, lane: Lane, ground: &Ground) {
        match self.stand_in {
            Some(draw) => draw(ui.painter(), lane),
            None if self.stands_there() && !self.rests => {
                (self.asleep, self.crowded) = (false, None);
                self.view.show(ui, page, lane, ground);
            }
            None => {}
        }
        if let Some(s) = self.standing.as_ref().filter(|_| !self.view.is_drawn()) {
            s.paint(ui.painter(), page, lane);
        }
    }

    /// After the page's content: it once more in front, while its hand lies on one of the page's cards.
    pub fn over(&mut self, ui: &egui::Ui) {
        self.view.over(ui);
    }

    /// The window has no room for it, once a frame: nothing is read, and after a while the graphics card has it back.
    pub fn no_room(&mut self) {
        if self.awake() && self.crowded.get_or_insert_with(Instant::now).elapsed() > CROWDED_FOR {
            self.unseen();
        }
    }

    /// Home was left for a while, or the window is not seen (`pages/lifecycle.rs`): what it has on the graphics card goes.
    pub fn unseen(&mut self) -> bool {
        let had = (!self.asleep && self.stands_there()) || self.standing.is_some();
        (self.standing, self.arriving, self.before) = (None, None, None);
        self.at_hand.clear();
        self.early.stop();
        self.leave_shapes();
        self.leave_menu();
        if had {
            self.asleep = true;
            self.view.sleep();
        }
        had
    }

    pub fn awake(&self) -> bool {
        (!self.asleep && self.stands_there()) || self.standing.is_some()
    }

    fn let_go(&mut self) {
        self.leaves = false;
        if self.has.take().is_some() | std::mem::take(&mut self.blank) {
            self.view.take_off();
            self.at_hand.hang(self.view.taken_off());
        }
    }

    /// Something made up stands in the lane (the screenshot review), `playing` this animation.
    pub fn stand_in(&mut self, draw: fn(&egui::Painter, Lane), playing: &str) {
        self.stand_in = Some(draw);
        self.playing = Some(playing.into());
    }

    /// A game starts or ends, whatever runs (the screenshot review).
    pub fn stage_game(&mut self, runs: bool) {
        self.game = Some(runs);
    }

    /// Nothing stands there and nothing is read; this is said of it (the same).
    pub fn stage_said(&mut self, said: Said) {
        (self.says, self.game) = (Some(said), Some(true));
    }

    /// The avatar worn has no files here (the same).
    pub fn stage_blank(&mut self, ctx: &egui::Context) {
        self.give(ctx, stand_in::character(), ANIMATIONS[0].id);
        (self.blank, self.says) = (true, Some(Said::Nowhere));
    }

    /// `character` is shown, whoever wears what (the screenshot review), `playing` this animation.
    pub fn give(&mut self, ctx: &egui::Context, character: Arc<Character>, playing: &str) {
        (self.given, self.has) = (Some(character.clone()), Some(character.avatar_id.clone()));
        let choice = std::mem::take(&mut self.choice);
        let character = self.dress("", Dressed::new(character, None, choice));
        self.view.set_character(ctx, Some(character));
        self.play(playing);
    }

    /// The same with these shapes to set, `None` while they are read, and so much of some of them chosen.
    pub fn stage_shapes(&mut self, rows: Option<Vec<(String, Option<String>, f32)>>, chosen: &[(&str, f32)]) {
        self.sliders.stage(rows);
        for (name, to) in chosen {
            let sliders::Shown::There(rows) = self.sliders.shown() else { return };
            let Some(at) = rows.iter().position(|r| r.name == *name) else { continue };
            self.set_shape(at, Some(*to), true);
        }
        self.sliders.hold(None);
    }
    /// No project of this computer has it (the same).
    pub fn stage_no_shapes(&mut self) {
        self.sliders.stage_nowhere();
    }

    /// The same with its own menu: none while it is read.
    pub fn stage_menu(&mut self, menu: Option<character::Menu>, chosen: &[(&str, f32)]) {
        self.menu.stage(menu);
        chosen.iter().for_each(|(param, to)| self.choice.set_param(param, Some(*to)));
    }
    /// No project of this computer has it (the same).
    pub fn stage_no_menu(&mut self) {
        self.menu.stage_nowhere();
    }
    /// The same with this that swings.
    pub fn stage_swings(&mut self, all: &[Swing], still: &[Swing]) {
        self.staged = Some(all.iter().map(|k| (*k, 1)).collect());
        still.iter().for_each(|k| self.choice.hold_still(*k, true));
    }

    /// The same with these parts, those too that are off or could not be read.
    pub fn stage_parts(&mut self, parts: Vec<Part>) {
        self.parts = parts;
        self.looks();
    }
}

#[cfg(test)]
impl Host {
    /// With no project of this computer, and what it keeps in `dir`.
    pub(crate) fn alone(dir: &Path) -> Self {
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.into(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.into())),
            choices: Arc::new(Kept::new(dir.into(), "avatar-parts.json")),
            game: None,
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            find: Arc::new(|_| None),
            files: Arc::new(|_, _| None),
            load: Arc::new(|_, _, _, _| Err(anyhow::anyhow!("no project"))),
        };
        Self { reader: Some(reader), ..Self::default() }
    }
    /// The one from another computer stands there: whether every picture of it is sharp.
    pub(crate) fn came(&self) -> Option<bool> {
        self.has.as_ref().and(self.from.as_ref()?.came).map(|c| c.1)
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
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.join("home"))),
            choices: Arc::new(Kept::new(dir.join("home"), "avatar-parts.json")),
            game: None,
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            find: {
                let (dir, scene) = (dir.clone(), scene.clone());
                Arc::new(move |a| (a != id(9)).then(|| Source { project: dir.clone(), scene_or_prefab: scene.clone(), object: "Fox".into(), avatar_id: a.into() }))
            },
            files: {
                let files = files.clone();
                Arc::new(move |_, _| Some(files.load(Ordering::Relaxed)))
            },
            load: {
                let (broken, loads, files) = (broken.clone(), loads.clone(), files.clone());
                Arc::new(move |s, _, _, _| {
                    loads.lock().unwrap().push(s.avatar_id.clone());
                    if broken.load(Ordering::Relaxed) { Err(anyhow::anyhow!("half written")) } else { Ok(character::Loaded { character: Arc::default(), parts: vec![], files: Some(files.load(Ordering::Relaxed)), keep: None }) }
                })
            },
        };
        let ctx = egui::Context::default();
        let mut host = Host { reader: Some(reader), ..Host::default() };
        // (Each answer comes from a thread that reads files: the clock is only against one that never does.)
        let until = |host: &mut Host, snap: &Snapshot, what: &dyn Fn(&Host) -> bool| {
            let began = Instant::now();
            loop {
                host.follow(&ctx, snap, |_| {});
                if what(host) {
                    return true;
                }
                if began.elapsed() > Duration::from_secs(60) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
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

    /// While a game runs nothing of an avatar is read or kept on the graphics card, whichever is put on; after it, the one worn is.
    #[test]
    fn nothing_is_read_while_a_game_runs() {
        let loads = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let dir = own::tests::folder("rests");
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.clone(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.clone())),
            choices: Arc::new(Kept::new(dir.clone(), "avatar-parts.json")),
            game: None,
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            find: Arc::new(|a| Some(Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
            files: Arc::new(|_, _| Some(1)),
            load: {
                let loads = loads.clone();
                Arc::new(move |_, _, _, _| {
                    loads.fetch_add(1, Ordering::Relaxed);
                    Ok(character::Loaded { character: Arc::default(), parts: vec![], files: Some(1), keep: None })
                })
            },
        };
        let ctx = egui::Context::default();
        let mut host = Host { reader: Some(reader), ..Host::default() };
        let mut game = wearing(1);
        game.vrchat.running = true;
        for n in 1..4 {
            game.public_avatars.wears = wearing(n).public_avatars.wears;
            (0..4).for_each(|_| host.follow(&ctx, &game, |_| {}));
            assert!(host.working.is_none() && !host.preparing() && host.view.is_empty() && host.said() == Said::Resting);
        }
        assert_eq!(loads.load(Ordering::Relaxed), 0);
        assert!(host.plays());
        assert!(own::tests::until(|| {
            host.follow(&ctx, &wearing(3), |_| {});
            host.has.as_deref() == Some(id(3).as_str())
        }));
        // The game again: what was read goes.
        game.public_avatars.wears = wearing(3).public_avatars.wears;
        host.follow(&ctx, &game, |_| {});
        assert!(host.view.is_empty() && loads.load(Ordering::Relaxed) == 1);
        // Wanted all the same: it is read and stands there, and goes again once it is not.
        game.settings.home.force_show = true;
        assert!(own::tests::until(|| {
            host.follow(&ctx, &game, |_| {});
            host.working.is_none() && !host.view.is_empty()
        }));
        assert!(host.spares(&ctx));
        assert!(host.plays() && host.said() != Said::Resting && host.has.as_deref() == Some(id(3).as_str()));
        game.settings.home.force_show = false;
        host.follow(&ctx, &game, |_| {});
        assert!(host.plays() && host.view.is_empty() && host.said() == Said::Resting);
        // The headset wears it before any game runs: the same.
        let mut worn = wearing(3);
        worn.steamvr.avatar_worn = true;
        worn.settings.home.force_show = true;
        for _ in 0..4 {
            host.follow(&ctx, &worn, |_| {});
        }
        assert!(host.view.is_empty() && host.said() == Said::Resting);
        let read = loads.load(Ordering::Relaxed);
        assert!(own::tests::until(|| {
            host.follow(&ctx, &wearing(3), |_| {});
            loads.load(Ordering::Relaxed) == read + 1
        }));
    }

    /// What was begun before Home was there is taken over: read once, and the page is woken for it. One of another avatar than the one
    /// worn by then is told to stop; beside a game nothing is begun.
    #[test]
    fn what_is_read_before_home_is_there_is_taken_over() {
        let dir = own::tests::folder("ahead");
        let loads = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.clone(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.clone())),
            choices: Arc::new(Kept::new(dir.clone(), "avatar-parts.json")),
            game: None,
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            find: Arc::new(|a| Some(Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
            files: Arc::new(|_, _| Some(1)),
            load: {
                let loads = loads.clone();
                Arc::new(move |_, _, _, _| {
                    loads.fetch_add(1, Ordering::Relaxed);
                    Ok(character::Loaded { character: Arc::default(), parts: vec![], files: Some(1), keep: None })
                })
            },
        };
        let ctx = egui::Context::default();
        let mut game = wearing(1);
        game.vrchat.running = true;
        assert!(ahead::made(&game, reader.clone()).is_none() && ahead::made(&Snapshot::new(Default::default()), reader.clone()).is_none());
        // Over before the page is there, or while it is.
        for before in [true, false] {
            let (soon, work) = ahead::made(&wearing(1), reader.clone()).unwrap();
            let mut host = Host { soon: Some(soon), ..Host::default() };
            let read = loads.load(Ordering::Relaxed);
            let mut work = Some(work);
            if before {
                work.take().unwrap().run();
            }
            host.follow(&ctx, &wearing(1), |_| {});
            assert!(host.working.is_some() && host.soon.is_none());
            if let Some(work) = work {
                work.run();
            }
            host.follow(&ctx, &wearing(1), |_| {});
            assert!(host.working.is_none() && host.has.as_deref() == Some(id(1).as_str()) && !host.view.is_empty());
            assert_eq!(loads.load(Ordering::Relaxed), read + 1);
        }
        let (soon, work) = ahead::made(&wearing(1), reader.clone()).unwrap();
        let mut host = Host { soon: Some(soon), reader: Some(reader), ..Host::default() };
        host.follow(&ctx, &wearing(2), |_| {});
        assert!(work.cancel.load(Ordering::Relaxed) && host.working.as_ref().is_some_and(|w| w.0 == id(2)));
        assert!(own::tests::until(|| {
            host.follow(&ctx, &wearing(2), |_| {});
            host.has.as_deref() == Some(id(2).as_str())
        }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The first look of an avatar put on is shown while the rest is read, and never one of an avatar that was taken off since, nor of
    /// one that stands there already.
    #[test]
    fn a_first_look_stands_there_until_the_whole_one_does() {
        let dir = own::tests::folder("first");
        let (go, goes) = channel::<()>();
        let (goes, files) = (Arc::new(Mutex::new(goes)), Arc::new(std::sync::atomic::AtomicU64::new(1)));
        let (whole, room) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        // How many readings began, and how many of what was sent they took.
        let (began, taken) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.clone(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.clone())),
            choices: Arc::new(Kept::new(dir.clone(), "avatar-parts.json")),
            game: None,
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            find: Arc::new(|a| Some(Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
            files: {
                let files = files.clone();
                Arc::new(move |_, _| Some(files.load(Ordering::Relaxed)))
            },
            load: {
                let (files, whole, room, began, taken) = (files.clone(), whole.clone(), room.clone(), began.clone(), taken.clone());
                Arc::new(move |s, _, _, first| {
                    began.fetch_add(1, Ordering::Relaxed);
                    let wait = || goes.lock().unwrap().recv().map(|_| taken.fetch_add(1, Ordering::Relaxed)).map_err(anyhow::Error::from);
                    wait()?;
                    if s.avatar_id == id(5) && !room.load(Ordering::Relaxed) {
                        return Err(fault(orbiters_projects::scene::prefab::NO_ROOM, Some(432), "432 MB"));
                    }
                    let updated = s.avatar_id == id(4);
                    first(Arc::default(), vec![], if updated { Sooner::Before } else { Sooner::Small });
                    wait()?;
                    anyhow::ensure!(!updated || whole.load(Ordering::Relaxed), "half written");
                    Ok(character::Loaded { character: Arc::default(), parts: vec![], files: Some(files.load(Ordering::Relaxed)), keep: None })
                })
            },
        };
        let ctx = egui::Context::default();
        let mut host = Host { reader: Some(reader), ..Host::default() };
        let until = |host: &mut Host, n: u8, what: &dyn Fn(&Host) -> bool| {
            own::tests::until(|| {
                host.follow(&ctx, &wearing(n), |_| {});
                what(host)
            })
        };
        let has = |host: &Host, n: u8| host.has.as_deref() == Some(id(n).as_str());
        assert!(until(&mut host, 1, &|h| h.working.is_some()) && host.has.is_none());
        go.send(()).unwrap();
        assert!(until(&mut host, 1, &|h| has(h, 1)));
        assert!(host.view.is_quick() && host.working.is_some() && host.from.is_none());
        go.send(()).unwrap();
        assert!(until(&mut host, 1, &|h| h.from.is_some()));
        assert!(has(&host, 1) && !host.view.is_quick() && host.working.is_none());
        // Saved again: it stands there as it was until all of it is read.
        files.store(2, Ordering::Relaxed);
        host.looked = None;
        assert!(until(&mut host, 1, &|h| h.working.is_some()));
        go.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        host.follow(&ctx, &wearing(1), |_| {});
        assert!(!host.view.is_quick() && host.working.is_some());
        go.send(()).unwrap();
        assert!(until(&mut host, 1, &|h| h.from.as_ref().unwrap().files == Some(2)));
        // Another one is put on before the first look of this one comes.
        // (Its reading is under way: one stopped before that would leave what is sent for it to the next.)
        let before = began.load(Ordering::Relaxed);
        assert!(until(&mut host, 2, &|h| h.working.is_some() && began.load(Ordering::Relaxed) > before));
        assert!(until(&mut host, 3, &|h| h.working.as_ref().is_some_and(|w| w.0 == id(3))));
        (0..3).for_each(|_| go.send(()).unwrap());
        assert!(until(&mut host, 3, &|h| {
            assert!(!has(h, 2));
            has(h, 3)
        }));
        go.send(()).unwrap();
        assert!(until(&mut host, 3, &|h| h.from.is_some() && taken.load(Ordering::Relaxed) == 8));
        // One that was kept by another version is another in more than its pictures; what cannot be read anew leaves it there.
        go.send(()).unwrap();
        assert!(until(&mut host, 4, &|h| has(h, 4)));
        assert!(!host.view.is_quick() && host.from.is_none());
        go.send(()).unwrap();
        assert!(until(&mut host, 4, &|h| h.from.is_some()));
        assert!(has(&host, 4) && !host.unreadable);
        // It was being written only: it is read again though nothing kept says that a file changed.
        whole.store(true, Ordering::Relaxed);
        host.looked = None;
        (0..2).for_each(|_| go.send(()).unwrap());
        assert!(until(&mut host, 4, &|h| h.working.is_none() && h.looked.is_some()));
        assert!(has(&host, 4) && host.from.as_ref().is_some_and(|f| !f.old));
        // One there was no memory for is read again though none of its files changed.
        go.send(()).unwrap();
        assert!(until(&mut host, 5, &|h| h.unreadable));
        assert!(host.has.is_none() && host.fails.0 == 1);
        room.store(true, Ordering::Relaxed);
        host.looked = None;
        (0..2).for_each(|_| go.send(()).unwrap());
        assert!(until(&mut host, 5, &|h| has(h, 5) && h.from.as_ref().is_some_and(|f| !f.again())));
        assert!(!host.unreadable && host.fails.0 == 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A part that is off in the game is only named until it is switched on: then the avatar is read once more, with it. Off and on again
    /// nothing is read, and the headset wears the same parts.
    #[test]
    fn a_part_that_is_off_is_read_once_it_is_switched_on() {
        use orbiters_character::made_up::{character, dressed, Build};
        let dir = own::tests::folder("off-parts");
        let whole = Arc::new(dressed(character(Build::HUMAN)));
        let loads = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.clone(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.clone())),
            choices: Arc::new(Kept::new(dir.clone(), "avatar-parts.json")),
            game: Some(dir.join("game")),
            find: Arc::new(|a| Some(Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
            files: Arc::new(|_, wearing| Some(1 + wearing.on.len() as u64)),
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            load: {
                let (whole, loads) = (whole.clone(), loads.clone());
                Arc::new(move |_, wearing, _, _| {
                    loads.lock().unwrap().push(wearing.on.iter().cloned().collect());
                    let mut parts = whole.parts();
                    let last = parts.last_mut().unwrap();
                    last.worn = false;
                    let mut character = whole.clone();
                    if !wearing.on.contains(&last.key) {
                        last.is = Is::Named;
                        Arc::make_mut(&mut character).meshes.pop();
                    }
                    Ok(character::Loaded { character, parts, files: Some(1 + wearing.on.len() as u64), keep: None })
                })
            },
        };
        let ctx = egui::Context::default();
        let mut host = Host { reader: Some(reader.clone()), ..Host::default() };
        let mut until = |host: &mut Host, what: &dyn Fn(&Host) -> bool| {
            assert!(own::tests::until(|| {
                host.follow(&ctx, &wearing(1), |_| {});
                what(host)
            }));
        };
        until(&mut host, &|h| h.from.is_some());
        let hat = host.parts().last().unwrap().clone();
        assert!(!hat.worn && hat.is == Is::Named && !host.is_on(&hat) && !host.is_changed());
        assert!(host.parts().iter().filter(|p| p.key != hat.key).all(|p| host.is_on(p)));
        host.switch(Some(&hat), true);
        assert!(host.is_on(&hat) && host.is_changed());
        until(&mut host, &|h| h.working.is_none() && h.parts().last().unwrap().mesh().is_some());
        assert_eq!(*loads.lock().unwrap(), [vec![], vec![hat.key.clone()]]);
        assert!(host.is_on(&hat) && host.choice.hidden(host.parts()).is_empty());
        // As the headset reads it.
        assert!(own::tests::until(|| reader.choices.of(&id(1)).is_some_and(|c| c.on().contains(&hat.key))));
        let Found::Ready(d) = reader.read(&id(1), None, None, None, None, Default::default(), &mut |_| {}).found else { panic!("it is there") };
        assert!(d.parts == host.parts() && d.character.meshes.len() == whole.meshes.len() && d.choice.hidden(&d.parts).is_empty());
        let read = loads.lock().unwrap().len();
        for on in [false, true, false] {
            host.switch(Some(&hat), on);
            for _ in 0..3 {
                host.follow(&ctx, &wearing(1), |_| {});
            }
            assert_eq!(host.choice.hidden(host.parts()).iter().filter(|h| **h).count(), usize::from(!on));
        }
        assert!(loads.lock().unwrap().len() == read && !host.is_changed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What its own menu takes off is gone at once, before the avatar is read again with what was set; that is kept for the headset and
    /// the desktop too, with what hangs still, for which nothing is read.
    #[test]
    fn its_own_menu_is_shown_at_once_and_read_once_for_each_press() {
        use orbiters_character::made_up::{character, dressed, Build};
        let dir = own::tests::folder("own-menu");
        let whole = Arc::new(dressed(character(Build::HUMAN)));
        let hat = whole.parts().last().unwrap().key.clone();
        let loads = Arc::new(Mutex::new(Vec::<Vec<(String, f32)>>::new()));
        let (go, goes) = channel::<()>();
        let goes = Arc::new(Mutex::new(goes));
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.clone(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.clone())),
            choices: Arc::new(Kept::new(dir.clone(), "avatar-parts.json")),
            game: Some(dir.join("game")),
            find: Arc::new(|a| Some(Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
            files: Arc::new(|_, wearing| Some(1 + wearing.set.len() as u64)),
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: {
                let hat = hat.clone();
                Arc::new(move |_, wearing, _| {
                    assert!(wearing.set.is_empty(), "as it is in the game");
                    let hat = character::Control { path: vec!["Hat".into()], kind: character::Kind::Switch, param: "Hat".into(), value: 1.0, now: 1.0, reads: character::Reads::Whole, shows: Default::default(), parts: vec![(hat.clone(), false)], brings: character::Brings { on: vec![], off: vec![character::Brought { param: "Hair".into(), to: 1.0, own: 0.0 }] } };
                    Ok(character::Menu { controls: vec![hat], ..Default::default() })
                })
            },
            load: {
                let (whole, loads, hat) = (whole.clone(), loads.clone(), hat.clone());
                Arc::new(move |_, wearing, _, _| {
                    goes.lock().unwrap().recv()?;
                    loads.lock().unwrap().push(wearing.set.clone().into_iter().collect());
                    let mut parts = whole.parts();
                    parts.iter_mut().filter(|p| p.key == hat).for_each(|p| p.worn = wearing.set.is_empty());
                    Ok(character::Loaded { character: whole.clone(), parts, files: Some(1 + wearing.set.len() as u64), keep: None })
                })
            },
        };
        let ctx = egui::Context::default();
        let mut host = Host { reader: Some(reader.clone()), ..Host::default() };
        let until = |host: &mut Host, what: &dyn Fn(&Host) -> bool| {
            assert!(own::tests::until(|| {
                host.follow(&ctx, &wearing(1), |_| {});
                host.look_at_menu(&ctx, &wearing(1), true);
                what(host)
            }));
        };
        go.send(()).unwrap();
        until(&mut host, &|h| h.from.is_some() && matches!(h.menu(), menu::Shown::There(..)));
        let menu::Shown::There([row], false) = host.menu() else { panic!("one row") };
        let menu::Is::Switch(item) = row.is.clone() else { panic!("{row:?}") };
        assert_eq!(host.param(&item), (1.0, false));
        let hidden = |host: &Host| host.view.looks().hidden.iter().filter(|h| **h).count();
        assert_eq!(hidden(&host), 0);
        host.set_param(&item, Some(0.0), false);
        assert_eq!((host.param(&item), hidden(&host), host.is_changed()), ((0.0, true), 1, true));
        for _ in 0..20 {
            host.follow(&ctx, &wearing(1), |_| {});
        }
        assert!(host.follows().is_some() && loads.lock().unwrap().len() == 1);
        go.send(()).unwrap();
        until(&mut host, &|h| h.follows().is_none() && h.working.is_none());
        assert_eq!(*loads.lock().unwrap(), [vec![], vec![("Hair".to_owned(), 1.0), ("Hat".to_owned(), 0.0)]], "what goes with it in the game is set as well");
        assert_eq!(hidden(&host), 1);
        // What hangs still is no reason to read it, and all of it is kept for whoever else shows the avatar.
        host.hold_still(&[Swing::Tail], true);
        (0..20).for_each(|_| host.follow(&ctx, &wearing(1), |_| {}));
        assert!(loads.lock().unwrap().len() == 2 && host.view.looks().still.contains(&Swing::Tail));
        assert!(own::tests::until(|| reader.choices.of(&id(1)).is_some_and(|c| c.param("Hat") == Some(0.0) && c.still().contains(&Swing::Tail))));
        // All of it is as in the game again.
        host.switch(None, true);
        assert!(!host.is_changed() && hidden(&host) == 0 && host.view.looks().still.is_empty());
        go.send(()).unwrap();
        until(&mut host, &|h| h.follows().is_none() && h.working.is_none());
        assert!(loads.lock().unwrap().len() == 3 && hidden(&host) == 0);
        drop(go);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A slider moves the avatar that stands there while it is held, with nothing read for it and nothing drawn anew once it rests; when nobody
    /// is at the shapes any more it is read with what was chosen, once, and looks the same.
    #[test]
    fn a_shape_is_moved_on_the_graphics_card_and_read_once_nobody_is_at_it() {
        use orbiters_character::format::Shape as Worn;
        use orbiters_projects::scene::model::BlendShape;
        let Ok(mut gpu) = orbiters_ui::offscreen::Offscreen::new() else { return };
        let dir = own::tests::folder("shapes");
        let whole = orbiters_character::made_up::character(orbiters_character::made_up::Build::HUMAN);
        let k = (0..whole.meshes.len()).max_by_key(|k| whole.meshes[*k].positions.len()).unwrap();
        let body = whole.meshes[k].clone();
        let (low, high) = body.positions.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.y), a.1.max(p.y)));
        let belly: Vec<(u32, [f32; 3])> = (0..body.positions.len()).filter(|i| (0.5..0.7).contains(&((body.positions[*i].y - low) / (high - low))) && body.normals[*i].z.abs() > 0.4).map(|i| (i as u32, (body.normals[i] * 0.12).to_array())).collect();
        let shape = move |name: &str, own: f32| (character::Settable { part: "Body".into(), mesh: 0, name: name.into(), own }, BlendShape { name: name.into(), frames: vec![(100.0, belly.clone())], default_weight: 0.0 });
        let parts = move || vec![Part { name: "Body".into(), key: "Body".into(), worn: true, is: Is::Read(k), told: false }, Part { name: "Hat".into(), key: "Hat".into(), worn: false, is: Is::Named, told: false }];
        let loads = Arc::new(Mutex::new(Vec::<Set>::new()));
        // (As kept before the project had the mesh anew, with a corner more.)
        let before = Arc::new(AtomicBool::new(false));
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.clone(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.clone())),
            choices: Arc::new(Kept::new(dir.clone(), "avatar-parts.json")),
            game: None,
            find: Arc::new(|a| Some(Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
            files: Arc::new(|_, _| Some(1)),
            load: {
                let (loads, whole, shape, before) = (loads.clone(), whole.clone(), shape.clone(), before.clone());
                Arc::new(move |_, wearing, _, _| {
                    loads.lock().unwrap().push(wearing.shapes.clone());
                    let mut c = whole.clone();
                    if let Some(weight) = choice::shape(&wearing.shapes, "Body", "Belly") {
                        // (With the way it turns the surface, as the reading works it out.)
                        let one = character::Shapes::new(vec![c.meshes[k].clone()], vec![shape("Belly", 0.0)]);
                        let moves = one.moves(0, &|_| 0.0, weight, &character::Limits::default())?;
                        let offsets = moves.iter().map(|m| (m.corner, m.by, m.turn)).collect();
                        c.meshes[k].shapes.push(Worn { name: "Belly".into(), weight, offsets });
                    } else if before.load(Ordering::Relaxed) {
                        let m = &mut c.meshes[k];
                        m.positions.extend_from_within(..1);
                        m.normals.extend_from_within(..1);
                        m.uvs.extend_from_within(..1);
                        m.joints.extend_from_within(..1);
                        m.weights.extend_from_within(..1);
                        m.tangents.extend_from_within(..m.tangents.len().min(1));
                    }
                    Ok(character::Loaded { character: Arc::new(c), parts: parts(), files: Some(1), keep: None })
                })
            },
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            shapes: {
                let body = body.clone();
                // (Not in the order they are shown in, and more of them than meshes.)
                let made = [shape("Tail", 0.0), shape("Belly", 0.0)];
                Arc::new(move |_, _, _| Ok(character::Shapes::new(vec![body.clone()], made.iter().map(|(s, b)| (s.clone(), BlendShape { name: b.name.clone(), frames: b.frames.clone(), default_weight: 0.0 })).collect())))
            },
        };
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut host = Host { reader: Some(reader.clone()), ..Host::default() };
        let mut t = 0.0;
        let mut frame = |host: &mut Host| {
            t += 1.0 / 60.0;
            let page = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 600.0));
            let input = egui::RawInput { screen_rect: Some(page), time: Some(t), focused: true, ..Default::default() };
            let window = view::Window { gpu: crate::gpu::Handles::of_offscreen(&gpu), still: true, paused: false, sparing: false, unseen: false };
            let draw = |ui: &mut egui::Ui| {
                view::tell(ui.ctx(), window.clone());
                host.follow(ui.ctx(), &wearing(1), |_| {});
                host.view.prepare(ui.ctx());
                host.view.show(ui, page, Lane { left: 120.0, right: 360.0, floor: 540.0, height: 420.0 }, &Ground::default());
            };
            gpu.frame(&ctx, input, draw, true).expect("a frame").expect("its picture")
        };
        let other = |a: &egui::ColorImage, b: &egui::ColorImage| a.pixels.iter().zip(&b.pixels).filter(|(a, b)| a.r().abs_diff(b.r()).max(a.g().abs_diff(b.g())).max(a.b().abs_diff(b.b())) > 12).count();
        let mut until = |host: &mut Host, what: &dyn Fn(&Host) -> bool| {
            assert!(own::tests::until(|| {
                frame(host);
                what(host)
            }));
            // (As it stands once it has come.)
            (0..90).for_each(|_| drop(frame(host)));
            frame(host)
        };
        let plain = until(&mut host, &|h| h.view.is_drawn() && h.working.is_none());
        let mut snap_ctx = |host: &mut Host, look: bool| host.look_at_shapes(&egui::Context::default(), &wearing(1), look);
        assert!(!host.is_changed() && matches!(host.shapes(), sliders::Shown::Closed));
        snap_ctx(&mut host, true);
        assert!(matches!(host.shapes(), sliders::Shown::Reading));
        until(&mut host, &|h| matches!(h.shapes(), sliders::Shown::There(r) if r.len() == 2));
        // It is dragged: the avatar follows, and nothing of it is kept or read.
        for to in [0.2, 0.9, 0.7] {
            host.set_shape(0, Some(to), true);
        }
        let dragged = until(&mut host, &|h| h.sliders.now.is_some());
        assert!(other(&plain, &dragged) > 300, "{}", other(&plain, &dragged));
        assert!(host.is_changed() && reader.choices.of(&id(1)).is_none());
        host.let_go_of_shape();
        let let_go = until(&mut host, &|h| h.sliders.now.as_ref().is_some_and(|n| n.at == 0.7));
        assert!(other(&dragged, &let_go) < 30, "{}", other(&dragged, &let_go));
        assert!(own::tests::until(|| reader.choices.of(&id(1)).is_some_and(|c| c.shape("Body", "Belly") == Some(0.7))));
        assert!(!host.sliders.stirs && !host.sliders.asked, "at rest there is nothing to do");
        host.looked = None;
        until(&mut host, &|h| h.working.is_none() && h.looked.is_some());
        assert_eq!(loads.lock().unwrap().len(), 1, "while somebody is at them nothing is read");
        // Nobody is at them any more.
        snap_ctx(&mut host, false);
        let came = host.view.came();
        let read = until(&mut host, &|h| h.view.came() != came && h.working.is_none());
        assert!(other(&let_go, &read) < 200 && other(&plain, &read) > 300, "{}", other(&let_go, &read));
        host.looked = None;
        until(&mut host, &|h| h.working.is_none() && h.looked.is_some());
        assert_eq!(loads.lock().unwrap().len(), 2);
        // Opened again it begins where it was left, and all of it is undone.
        snap_ctx(&mut host, true);
        until(&mut host, &|h| matches!(h.shapes(), sliders::Shown::There(_)));
        host.switch(None, true);
        let undone = until(&mut host, &|h| h.sliders.now.as_ref().is_some_and(|n| h.sliders.on[n.row] == 0.0));
        assert!(other(&plain, &undone) < 200, "{}", other(&plain, &undone));
        assert!(!host.is_changed() && own::tests::until(|| reader.choices.of(&id(1)).is_none()));
        // A graphics card that does not do it: the same avatar stays while the slider is held, and it is read with the new value once let go
        // of, with the sliders still open.
        (host.sliders.refused, host.sliders.now) = (true, None);
        host.set_shape(0, Some(0.6), true);
        let (came, held) = (host.view.came(), until(&mut host, &|h| h.sliders.is_held()));
        assert!(host.shapes_follow_later() && host.view.came() == came && other(&undone, &held) < 30);
        assert_eq!(loads.lock().unwrap().len(), 2);
        host.let_go_of_shape();
        let read = until(&mut host, &|h| h.view.came() != came && h.working.is_none());
        assert!(other(&plain, &read) > 300 && matches!(host.shapes(), sliders::Shown::There(_)), "{}", other(&plain, &read));
        assert_eq!(loads.lock().unwrap().len(), 3);
        // The one that stands there is of a mesh the project has another of by now: as good as refused, but for that one alone. Read anew
        // it is dragged as any other.
        snap_ctx(&mut host, false);
        host.sliders = Default::default();
        before.store(true, Ordering::Relaxed);
        let came = host.view.came();
        host.switch(None, true);
        until(&mut host, &|h| h.view.came() != came && h.working.is_none());
        snap_ctx(&mut host, true);
        until(&mut host, &|h| matches!(h.shapes(), sliders::Shown::There(_)));
        host.set_shape(0, Some(0.6), true);
        let came = host.view.came();
        until(&mut host, &|h| h.shapes_follow_later());
        assert!(host.sliders.now.is_none() && host.view.came() == came);
        host.let_go_of_shape();
        until(&mut host, &|h| h.view.came() != came && h.working.is_none());
        assert_eq!(loads.lock().unwrap().len(), 5);
        assert!(!host.shapes_follow_later());
        let there = until(&mut host, &|h| h.working.is_none());
        host.set_shape(0, Some(0.1), true);
        let dragged = until(&mut host, &|h| h.sliders.now.is_some());
        assert!(!host.shapes_follow_later() && other(&there, &dragged) > 300, "{}", other(&there, &dragged));
        assert_eq!(loads.lock().unwrap().len(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Home with an avatar of a project here, and what is kept in `dir`.
    fn wears(dir: &Path, dressed: &Arc<Character>, n: u8) -> Host {
        let ctx = egui::Context::default();
        let reader = Reader {
            projects: dir.join("projects.json"),
            own: dir.to_path_buf(),
            folders: Folders::at(dir.join("link")),
            copies: Arc::new(Copies::new(dir.to_path_buf())),
            choices: Arc::new(Kept::new(dir.to_path_buf(), "avatar-parts.json")),
            game: None,
            shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
            find: Arc::new(|a| Some(Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
            files: Arc::new(|_, _| Some(1)),
            load: {
                let dressed = dressed.clone();
                Arc::new(move |_, _, _, _| Ok(character::Loaded { character: dressed.clone(), parts: dressed.parts(), files: Some(1), keep: None }))
            },
        };
        let mut host = Host { reader: Some(reader), ..Host::default() };
        assert!(own::tests::until(|| {
            host.follow(&ctx, &wearing(n), |_| {});
            host.has.as_deref() == Some(id(n).as_str())
        }));
        host
    }

    /// A page with Home's avatar alone on it, on a graphics card.
    struct Page {
        gpu: orbiters_ui::offscreen::Offscreen,
        ctx: egui::Context,
        host: Host,
        loads: Arc<Mutex<Vec<String>>>,
        dir: PathBuf,
        t: f64,
        points: Option<String>,
    }

    impl Page {
        /// Every avatar has a project here but the ninth.
        fn new(name: &str) -> Option<Self> {
            let gpu = orbiters_ui::offscreen::Offscreen::new().ok()?;
            let (dir, loads) = (own::tests::folder(name), Arc::new(Mutex::new(vec![])));
            let reader = Reader {
                projects: dir.join("projects.json"),
                own: dir.clone(),
                folders: Folders::at(dir.join("link")),
                copies: Arc::new(Copies::new(dir.clone())),
                choices: Arc::new(Kept::new(dir.clone(), "avatar-parts.json")),
                game: None,
                shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
                menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
                find: Arc::new(|a| (a != id(9)).then(|| Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
                files: Arc::new(|_, _| Some(1)),
                load: {
                    let (loads, made) = (loads.clone(), Arc::new(orbiters_character::made_up::character(orbiters_character::made_up::Build::HUMAN)));
                    Arc::new(move |s, _, _, _| {
                        loads.lock().unwrap().push(s.avatar_id.clone());
                        Ok(character::Loaded { character: made.clone(), parts: made.parts(), files: Some(1), keep: None })
                    })
                },
            };
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            Some(Self { gpu, ctx, host: Host { reader: Some(reader), ..Host::default() }, loads, dir, t: 0.0, points: None })
        }

        /// Which avatar is on the page after one more frame.
        fn frame(&mut self, snap: &Snapshot) -> Option<String> {
            self.t += 1.0 / 60.0;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 600.0));
            let mut input = egui::RawInput { screen_rect: Some(screen), time: Some(self.t), ..Default::default() };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().focused = Some(true);
            let window = view::Window { gpu: crate::gpu::Handles::of_offscreen(&self.gpu), still: false, paused: false, sparing: false, unseen: false };
            let (host, points) = (&mut self.host, self.points.as_deref());
            let draw = |ui: &mut egui::Ui| {
                ui.painter().rect_filled(screen, 0.0, egui::Color32::from_rgb(14, 16, 22));
                orbiters_ui::surroundings::mark(ui.painter(), screen);
                view::tell(ui.ctx(), window.clone());
                host.follow(ui.ctx(), snap, |_| {});
                host.show(ui, screen, Lane { left: 120.0, right: 360.0, floor: 540.0, height: 420.0 }, &Ground::default());
                host.look_ahead(ui.ctx(), snap, points);
            };
            self.gpu.frame(&self.ctx, input, draw, true).expect("a frame");
            self.host.view.is_drawn().then(|| self.host.view.wears().unwrap_or("small").to_string())
        }
        /// Frames until this one is on the page; there is one on it in each of them.
        fn becomes(&mut self, snap: &Snapshot, n: u8) -> bool {
            let stood = self.host.view.is_drawn();
            own::tests::until(|| {
                let on = self.frame(snap);
                assert!(!stood || on.is_some(), "the place was empty");
                on == Some(id(n))
            })
        }
        fn loads(&self) -> usize {
            self.loads.lock().unwrap().len()
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// `worn` is worn, and `n` was pressed.
    fn pressed(worn: u8, n: u8, state: crate::parts::public_avatars::EquipState) -> Snapshot {
        let mut s = wearing(worn);
        s.public_avatars.equip = Some(crate::parts::public_avatars::Equip { id: id(n), name: String::new(), state, serial: 1, previous: None, undo_of: None, account: None });
        s
    }

    /// The one pressed takes the place of the one worn before VRChat has answered, which stands there until then; refused, that one is back
    /// with the next frame and nothing is read for it, however far the new one had come. After a while nothing of the other one is kept.
    #[test]
    fn the_one_pressed_stands_there_and_a_refusal_brings_the_other_back_at_once() {
        use crate::parts::public_avatars::{EquipState::*, Why};
        let Some(mut p) = Page::new("pressed") else { return };
        assert!(p.becomes(&wearing(1), 1));
        let refused = pressed(1, 2, Failed(Why::DidNotFollow));
        // Refused while it is read.
        p.frame(&pressed(1, 2, Busy));
        assert_eq!(p.frame(&refused), Some(id(1)));
        let came = p.host.view.came();
        assert!(own::tests::until(|| {
            assert_eq!(p.frame(&refused), Some(id(1)));
            p.host.working.is_none()
        }));
        assert_eq!(p.host.view.came(), came);
        // Refused when it stands there.
        assert!(p.becomes(&pressed(1, 2, Busy), 2));
        let loads = p.loads();
        assert_eq!(p.frame(&refused), Some(id(1)));
        assert!(own::tests::until(|| {
            p.frame(&refused);
            p.host.working.is_none() && p.host.looked.is_some()
        }));
        assert_eq!((p.loads(), p.host.has.clone()), (loads, Some(id(1))));
        // Pressed again: it is still at hand.
        assert_eq!(p.frame(&pressed(1, 2, Busy)), Some(id(2)));
        assert_eq!((p.loads(), p.host.at_hand.has()), (loads, vec![id(1).as_str()]));
        p.host.at_hand.ages();
        p.frame(&pressed(1, 2, Busy));
        assert!(p.host.at_hand.has().is_empty() && p.host.view.is_drawn());
    }

    /// The avatar was read anew, and what another version read of it stands there until the graphics card has that: no picture of the gallery
    /// is made of the old one, and with another avatar put on in between, the old one is not taken for the new.
    #[test]
    fn an_old_one_is_never_taken_for_the_one_read_anew() {
        let Some(mut p) = Page::new("old") else { return };
        let (go, goes) = channel::<()>();
        let (goes, updated) = (Mutex::new(goes), AtomicBool::new(true));
        let reader = p.host.reader.as_mut().unwrap();
        let load = reader.load.clone();
        reader.load = Arc::new(move |s, w, cancel, first| {
            if updated.swap(false, Ordering::Relaxed) {
                let old = load(s, w, cancel.clone(), first)?;
                first(old.character, old.parts, Sooner::Before);
                goes.lock().unwrap().recv()?;
            }
            load(s, w, cancel, first)
        });
        assert!(own::tests::until(|| p.frame(&wearing(1)).is_some()));
        go.send(()).unwrap();
        // (No frame is drawn: what is made does not take its place yet.)
        let ctx = p.ctx.clone();
        assert!(own::tests::until(|| {
            p.host.follow(&ctx, &wearing(1), |_| {});
            p.host.from.is_some()
        }));
        p.host.picture_all(&ctx, "a look");
        assert!(p.host.stills.is_none(), "pictures of the old one");
        let reads = |p: &Page| p.loads.lock().unwrap().iter().filter(|a| **a == id(1)).count();
        let before = reads(&p);
        [2, 1].iter().for_each(|n| p.host.follow(&ctx, &wearing(*n), |_| {}));
        // (The old one stands there until a new one is made. Taken for it, it would stay, and nothing would be read again.)
        let stands = own::tests::until(|| {
            let on = p.frame(&wearing(1));
            assert!(on.is_some(), "the place was empty");
            on == Some(id(1)) && p.host.view.twin().is_some() && reads(&p) > before
        });
        assert_eq!((stands, reads(&p)), (true, before + 1));
    }

    /// The pointer rests on a card: that avatar is made ready beside the one that stands there, which it does not touch, and pressed it
    /// is there with the next frame.
    #[test]
    fn the_one_the_pointer_rests_on_is_there_with_the_press() {
        let Some(mut p) = Page::new("points") else { return };
        assert!(p.becomes(&wearing(1), 1));
        p.points = Some(id(3));
        assert!(own::tests::until(|| {
            assert_eq!(p.frame(&wearing(1)), Some(id(1)));
            !p.host.at_hand.has().is_empty()
        }));
        (0..5).for_each(|_| drop(p.frame(&wearing(1))));
        assert_eq!(p.loads(), 2, "read once");
        // (Pressed on Home itself: the service has not heard of it.)
        p.host.press(Some((id(3), Instant::now())));
        assert_eq!(p.frame(&wearing(1)), Some(id(3)));
        assert_eq!(p.loads(), 2);
        // A pointer left lying on a card holds nothing for ever, and does not have it made again and again.
        p.host.press(None);
        assert_eq!(p.frame(&wearing(1)), Some(id(1)));
        p.points = Some(id(2));
        assert!(own::tests::until(|| {
            p.frame(&wearing(1));
            p.host.at_hand.has().contains(&id(2).as_str())
        }));
        p.host.at_hand.ages();
        (0..5).for_each(|_| drop(p.frame(&wearing(1))));
        assert!(p.host.at_hand.has().is_empty() && !p.host.at_hand.is_coming(&id(2)));
        assert_eq!(p.loads(), 3);
    }

    /// One pressed that no project here has: the page is told that the one before it stands there for another, no other computer is asked
    /// before VRChat has said yes, and refused, the one before it stands there as itself.
    #[test]
    fn one_that_no_project_has_is_not_taken_for_the_one_before_it() {
        use crate::parts::public_avatars::{EquipState::*, Why};
        let Some(mut p) = Page::new("nowhere") else { return };
        assert!(p.becomes(&wearing(1), 1));
        assert!(own::tests::until(|| {
            p.frame(&pressed(1, 9, Busy));
            p.host.stands_for_another()
        }));
        assert!(p.host.asks().is_empty());
        assert_eq!(p.frame(&pressed(1, 9, Failed(Why::DidNotFollow))), Some(id(1)));
        assert!(!p.host.stands_for_another());
        // Worn: there is nothing of it to show.
        // A plain figure that says so takes the place of the one before it, and stays as the avatar is looked for again.
        let plain = Some(orbiters_character::made_up::armature::ID.to_string());
        assert!(own::tests::until(|| p.frame(&wearing(9)) == plain));
        assert!(p.host.ready() && p.host.is_blank() && p.host.has.is_none() && p.host.parts().is_empty() && p.host.said() == Said::Nowhere);
        p.host.look_now();
        for _ in 0..5 {
            assert_eq!(p.frame(&wearing(9)), plain);
            std::thread::sleep(Duration::from_millis(20));
        }
        // Another without files: it stays; one that is here: that comes.
        assert_eq!(p.frame(&wearing(8)), plain);
        assert_eq!(p.frame(&wearing(1)), Some(id(1)));
        assert!(!p.host.is_blank() && p.host.said() == Said::Nothing);
    }

    /// What was taken off an avatar stays off it, and on every other; two parts of one name are two.
    #[test]
    fn what_was_taken_off_an_avatar_stays_off() {
        let dir = own::tests::folder("parts");
        let mut dressed = {
            use orbiters_character::made_up::{character, dressed, Build};
            dressed(character(Build::HUMAN))
        };
        let twin = dressed.meshes.last().unwrap().clone();
        dressed.meshes.push(twin);
        let dressed = Arc::new(dressed);
        let wears = |n: u8| wears(&dir, &dressed, n);
        let mut host = wears(1);
        let parts = host.parts().to_vec();
        let last = parts.last().unwrap().clone();
        assert!(parts.len() > 2 && parts.iter().all(|p| host.is_on(p)) && host.choice.hidden(host.parts()).is_empty());
        // (In this order only the last of the three kept is what is waited for below.)
        host.switch(Some(&parts[0]), false);
        host.switch(Some(&last), false);
        host.switch(Some(&parts[0]), true);
        assert_eq!(host.choice.hidden(host.parts()).iter().filter(|h| **h).count(), 1);
        assert!(host.choice.hidden(host.parts())[last.mesh().unwrap()] && parts.iter().filter(|p| p.name == last.name).count() == 2);
        let mut only = Choice::default();
        only.switch(&last, false);
        assert!(own::tests::until(|| Kept::<Choice>::new(dir.clone(), "avatar-parts.json").of(&id(1)).as_ref() == Some(&only)));
        // The next time, and on another one.
        let mut again = wears(1);
        assert!(!again.is_on(&last) && again.is_on(&parts[0]));
        assert!(wears(2).parts().iter().all(|p| wears(2).is_on(p)));
        again.switch(None, true);
        assert!(own::tests::until(|| Kept::<Choice>::new(dir.clone(), "avatar-parts.json").of(&id(1)).is_none()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An intimate part is off whatever the game says, here and as another computer sends it, until somebody puts it on; that stays.
    #[test]
    fn an_intimate_part_waits_to_be_put_on() {
        let dir = own::tests::folder("starts-off");
        let mut whole = {
            use orbiters_character::made_up::{character, dressed, Build};
            dressed(character(Build::HUMAN))
        };
        whole.meshes.last_mut().unwrap().name = "Canine_Cock".into();
        let whole = Arc::new(whole);
        assert!(whole.parts().iter().all(|p| p.worn), "on in the game");
        let mut host = wears(&dir, &whole, 1);
        let part = host.parts().last().unwrap().clone();
        let hidden = |host: &Host| host.choice.hidden(host.parts());
        assert!(!host.is_on(&part) && part.mesh().is_some() && !host.is_changed() && hidden(&host)[part.mesh().unwrap()]);
        assert!(host.parts().iter().rev().skip(1).all(|p| p.worn && host.is_on(p)));
        let sent = Dressed::new(whole.clone(), None, Choice::default());
        assert_eq!(sent.choice.hidden(&sent.parts), hidden(&host));
        host.switch(Some(&part), true);
        assert!(host.is_on(&part) && hidden(&host).is_empty());
        assert!(own::tests::until(|| Kept::<Choice>::new(dir.clone(), "avatar-parts.json").of(&id(1)).is_some_and(|c| c.on().contains(&part.key))));
        // The next time, and on another one.
        let mut again = wears(&dir, &whole, 1);
        assert!(again.is_on(&part) && hidden(&again).is_empty() && !wears(&dir, &whole, 2).is_on(&part));
        again.switch(None, true);
        assert!(!again.is_on(&part));
        assert!(own::tests::until(|| Kept::<Choice>::new(dir.clone(), "avatar-parts.json").of(&id(1)).is_none()));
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
