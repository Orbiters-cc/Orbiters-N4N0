//! What the person made theirs in some of the animations: the drawing it draws on the glass ("Hello in there"), the model it
//! holds ("Best friend") and those that come out of its hat ("Magic hat") and of the water ("Gone fishing"), and the picture on its
//! phone ("Eyes on the phone"). All are kept in a folder of their own on this computer (`orbiters_core::paths::home_dir`), never among
//! the settings, which may follow the person to another one. Files are read and written on workers.

use orbiters_character::acts::Plush;
use orbiters_character::extras::{Drawing, Extras, Model};
use orbiters_character::hat::{self, Thing, PLACES};
use orbiters_character::kept::{self, About};
use orbiters_character::model_file::{self, Unreadable};
use orbiters_character::screen::{self, Screen};
use orbiters_character::thing::Mesh;
use crate::controller::invite_picture::MAX_FILE;
use orbiters_core::locks::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// Lines from (0, 0), the top left, to (1, 1), as [`Drawing::new`] takes them.
pub type Strokes = Vec<Vec<[f32; 2]>>;

const DRAWING: &str = "drawing.json";
const FRIEND: &str = "friend.model";
const PHONE: &str = "phone.model";
const THINGS: [&str; PLACES] = ["hat-1.model", "hat-2.model", "hat-3.model"];
const CATCH: [&str; PLACES] = ["catch-1.model", "catch-2.model", "catch-3.model"];

/// Whose place it is a model of the person's own takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whose {
    /// Who it holds.
    Friend,
    /// What comes out of the hat, from 0.
    Hat(usize),
    /// What is on its hook, from 0.
    Catch(usize),
    /// What its phone shows: a picture.
    Phone,
}

/// What the folder holds.
#[derive(Default)]
pub struct Found {
    strokes: Strokes,
    friend: Option<About>,
    things: [Option<About>; PLACES],
    catch: [Option<About>; PLACES],
    phone: Option<About>,
}

/// Reads it, on the worker that reads the avatar. A file that is not what it should be is as none.
pub fn read(folder: &Path) -> Found {
    let strokes = std::fs::read(folder.join(DRAWING)).ok().and_then(|b| serde_json::from_slice::<Strokes>(&b).ok()).unwrap_or_default();
    Found { strokes: if Drawing::new(&strokes).is_some() { strokes } else { vec![] }, friend: kept::about(&folder.join(FRIEND)), things: THINGS.map(|f| kept::about(&folder.join(f))), catch: CATCH.map(|f| kept::about(&folder.join(f))), phone: kept::about(&folder.join(PHONE)) }
}

/// Writes to one file one after another, on workers; what was asked for last is what stays.
#[derive(Clone, Default)]
struct Keeper {
    turn: Arc<AtomicU64>,
    one: Arc<Mutex<()>>,
    /// The last of them did not go well.
    failed: Arc<AtomicBool>,
}

impl Keeper {
    fn turn(&self) -> u64 {
        self.turn.fetch_add(1, Ordering::AcqRel) + 1
    }
    /// Does `write` if nothing was asked for after `turn`. Whether it is done.
    fn write(&self, turn: u64, write: impl FnOnce() -> std::io::Result<()>) -> bool {
        let _one = self.one.locked();
        if self.turn.load(Ordering::Acquire) != turn {
            return true;
        }
        let done = write();
        if let Err(e) = &done {
            log_info!("home character: what was chosen for an animation was not kept: {why}", why = e); // i18n: not shown (the log)
        }
        self.failed.store(done.is_err(), Ordering::Release);
        done.is_ok()
    }
    /// The same later, on a worker.
    fn later(&self, write: impl FnOnce() -> std::io::Result<()> + Send + 'static) {
        let (turn, keeper) = (self.turn(), self.clone());
        orbiters_core::threads::start("home-character-keep", move || {
            keeper.write(turn, write);
        });
    }
}

fn gone(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    orbiters_core::write_atomic(path, bytes)
}

/// What one of the animations makes of a model.
trait Made: Sized + Send + Sync + 'static {
    /// The person's file.
    fn read(path: &Path) -> Result<Arc<Mesh>, Unreadable> {
        model_file::read(path)
    }
    fn made(mesh: &Mesh) -> Option<Self>;
    fn mark(&self) -> u64;
    /// What is kept of it, where that is less than all.
    fn less(_: &Mesh) -> Option<Arc<Mesh>> {
        None
    }
}
impl Made for Plush {
    fn made(mesh: &Mesh) -> Option<Self> {
        Some(Self::new(mesh))
    }
    fn mark(&self) -> u64 {
        Plush::mark(self)
    }
}
impl Made for Thing {
    fn made(mesh: &Mesh) -> Option<Self> {
        Self::new(mesh)
    }
    fn mark(&self) -> u64 {
        self.key
    }
    fn less(mesh: &Mesh) -> Option<Arc<Mesh>> {
        hat::light(mesh)
    }
}

impl Made for Screen {
    fn read(path: &Path) -> Result<Arc<Mesh>, Unreadable> {
        screen::with(picture(path)?.into_raw()).ok_or(Unreadable::Empty)
    }
    fn made(mesh: &Mesh) -> Option<Self> {
        Self::new(mesh)
    }
    fn mark(&self) -> u64 {
        self.key
    }
}

/// The picture at `path` as the phone shows it: upright, and as much of its middle as fills the screen.
fn picture(path: &Path) -> Result<image::RgbaImage, Unreadable> {
    use image::ImageDecoder as _;
    let long = std::fs::metadata(path).map_err(|_| Unreadable::Gone)?.len();
    if long > MAX_FILE {
        return Err(Unreadable::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| Unreadable::Gone)?;
    let broken = |_| Unreadable::Broken;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| Unreadable::Broken)?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(16_384), Some(16_384));
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(broken)?;
    let upright = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(broken)?;
    picture.apply_orientation(upright);
    let mut fills = picture.resize_to_fill(screen::PIXELS.0, screen::PIXELS.1, image::imageops::FilterType::Triangle).to_rgba8();
    // Nothing shows through a screen: what is clear in it is dark.
    fills.pixels_mut().for_each(|p| p.0 = [0, 1, 2, 3].map(|i| if i == 3 { 255 } else { (u16::from(p.0[i]) * u16::from(p.0[3]) / 255) as u8 }));
    Ok(fills)
}

/// A model a worker read.
type Brought<T> = Result<(About, Model<T>), Unreadable>;

/// The place for one model of the person's own.
struct Slot<T> {
    file: &'static str,
    is: Option<(About, Model<T>)>,
    keeper: Keeper,
    /// On its way: the file's name, and what the worker says.
    coming: Option<(String, Receiver<Brought<T>>)>,
    /// Why the last one chosen is not there.
    why_not: Option<Unreadable>,
}

/// The one that is kept there, read when it is to be seen.
fn kept_one<T: Made>(path: PathBuf, about: &About) -> Model<T> {
    let mark = about.mark;
    Model::new(mark, move || match kept::read(&path) {
        // (Another one may have taken its place since.)
        Ok((is, mesh)) => T::made(&mesh).filter(|_| is.mark == mark).map(Arc::new),
        Err(e) => {
            log_info!("home character: the person's own model was not read again: {why}", why = format!("{e:#}")); // i18n: not shown (the log)
            None
        }
    })
}

impl<T: Made> Slot<T>
where
    Model<T>: From<Arc<T>>,
{
    fn new(file: &'static str) -> Self {
        Self { file, is: None, keeper: Keeper::default(), coming: None, why_not: None }
    }
    fn found(&mut self, folder: &Path, about: Option<About>) {
        self.is = about.map(|about| {
            let model = kept_one(folder.join(self.file), &about);
            (about, model)
        });
    }
    fn model(&self) -> Option<Model<T>> {
        self.is.as_ref().map(|i| i.1.clone())
    }

    fn bring(&mut self, ctx: &egui::Context, folder: Option<&Path>, path: PathBuf) {
        self.why_not = None;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (tx, rx) = channel();
        let (ctx, of, keeper, turn) = (ctx.clone(), name.clone(), self.keeper.clone(), self.keeper.turn());
        let to = folder.map(|f| f.join(self.file));
        let began = orbiters_core::threads::start("home-character-model", move || {
            // (Whatever is in the file, the answer is one of these; a fault in what reads it is no reason to go down.)
            let brought = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let mesh = T::read(&path)?;
                let mesh = T::less(&mesh).unwrap_or(mesh);
                let made = Arc::new(T::made(&mesh).ok_or(Unreadable::Empty)?);
                let about = About { name: of, mark: made.mark() };
                let kept = to.filter(|to| {
                    keeper.write(turn, || put(to, &kept::write(&mesh, &about).map_err(std::io::Error::other)?))
                });
                let model = kept.map_or_else(|| made.into(), |at| kept_one(at, &about));
                Ok((about, model))
            }));
            let _ = tx.send(brought.unwrap_or(Err(Unreadable::Broken)));
            ctx.request_repaint();
        });
        if began {
            self.coming = Some((name, rx));
        }
    }

    fn take(&mut self) -> bool {
        let Some((_, rx)) = &self.coming else { return false };
        let brought = match rx.try_recv() {
            Ok(brought) => brought,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(Unreadable::Broken),
        };
        self.coming = None;
        match brought {
            Ok(model) => self.is = Some(model),
            Err(why) => self.why_not = Some(why),
        }
        self.why_not.is_none()
    }

    fn drop_it(&mut self, folder: Option<&Path>) {
        (self.is, self.coming, self.why_not) = (None, None, None);
        if let Some(path) = folder.map(|f| f.join(self.file)) {
            self.keeper.later(move || gone(&path));
        }
    }
}

pub struct Own {
    /// Where it is kept. None: it is only for now (the screenshot review, a developer's character).
    folder: Option<PathBuf>,
    /// The folder was looked into.
    pub known: bool,
    strokes: Strokes,
    drawings: Keeper,
    friend: Slot<Plush>,
    things: [Slot<Thing>; PLACES],
    catch: [Slot<Thing>; PLACES],
    phone: Slot<Screen>,
}

impl Default for Own {
    fn default() -> Self {
        Self { folder: None, known: false, strokes: vec![], drawings: Keeper::default(), friend: Slot::new(FRIEND), things: THINGS.map(Slot::new), catch: CATCH.map(Slot::new), phone: Slot::new(PHONE) }
    }
}

/// The same of whichever place it is.
macro_rules! slot {
    ($own:expr, $whose:expr, $s:ident => $do:expr) => {
        match $whose {
            Whose::Friend => {
                let $s = &$own.friend;
                $do
            }
            Whose::Phone => {
                let $s = &$own.phone;
                $do
            }
            Whose::Hat(i) => {
                let $s = &$own.things[i.min(PLACES - 1)];
                $do
            }
            Whose::Catch(i) => {
                let $s = &$own.catch[i.min(PLACES - 1)];
                $do
            }
        }
    };
}

impl Own {
    /// What was found in the folder it is kept in.
    pub fn found(&mut self, folder: PathBuf, found: Found) {
        self.friend.found(&folder, found.friend);
        self.phone.found(&folder, found.phone);
        for (slot, about) in self.things.iter_mut().chain(&mut self.catch).zip(found.things.into_iter().chain(found.catch)) {
            slot.found(&folder, about);
        }
        (self.strokes, self.folder, self.known) = (found.strokes, Some(folder), true);
    }

    pub fn extras(&self) -> Extras {
        Extras { drawing: Drawing::new(&self.strokes).map(Arc::new), plush: self.friend.model(), things: std::array::from_fn(|i| self.things[i].model()), catch: std::array::from_fn(|i| self.catch[i].model()), screen: self.phone.model() }
    }

    /// What it draws; nothing: its own drawings.
    pub fn strokes(&self) -> &Strokes {
        &self.strokes
    }

    /// The file whose model is there; none: what it has by itself.
    pub fn name(&self, whose: Whose) -> Option<&str> {
        slot!(self, whose, s => s.is.as_ref().map(|i| i.0.name.as_str()))
    }

    /// The file being read now.
    pub fn coming(&self, whose: Whose) -> Option<&str> {
        slot!(self, whose, s => s.coming.as_ref().map(|c| c.0.as_str()))
    }

    pub fn why_not(&self, whose: Whose) -> Option<Unreadable> {
        slot!(self, whose, s => s.why_not)
    }

    /// What was drawn, or chosen, is not on the disk: it is gone once N4N0 closes.
    pub fn drawing_unsaved(&self) -> bool {
        self.drawings.failed.load(Ordering::Acquire)
    }
    pub fn unsaved(&self, whose: Whose) -> bool {
        slot!(self, whose, s => s.keeper.failed.load(Ordering::Acquire))
    }

    /// It draws this from now on; nothing: what it draws by itself.
    pub fn draw(&mut self, strokes: Strokes) {
        self.strokes = strokes;
        let Some(path) = self.folder.as_ref().map(|f| f.join(DRAWING)) else { return };
        let strokes = self.strokes.clone();
        self.drawings.later(move || {
            if strokes.is_empty() {
                return gone(&path);
            }
            // (A ten thousandth of the pad is less than a pixel of it.)
            let strokes: Vec<Vec<[f64; 2]>> = strokes.iter().map(|s| s.iter().map(|p| p.map(|c| (f64::from(c) * 1e4).round() / 1e4)).collect()).collect();
            put(&path, &serde_json::to_vec(&strokes)?)
        });
    }

    /// Reads the model at `path` on a worker, and keeps a copy of what is seen of it: the person's file may go. Until it is there, and
    /// if it cannot be read, what was there stays.
    pub fn bring(&mut self, ctx: &egui::Context, whose: Whose, path: PathBuf) {
        match whose {
            Whose::Friend => self.friend.bring(ctx, self.folder.as_deref(), path),
            Whose::Phone => self.phone.bring(ctx, self.folder.as_deref(), path),
            Whose::Hat(i) => self.things[i.min(PLACES - 1)].bring(ctx, self.folder.as_deref(), path),
            Whose::Catch(i) => self.catch[i.min(PLACES - 1)].bring(ctx, self.folder.as_deref(), path),
        }
    }

    /// What the workers brought, once a frame. True: there is another one now.
    pub fn take(&mut self) -> bool {
        self.things.iter_mut().chain(&mut self.catch).fold(self.friend.take() | self.phone.take(), |new, s| s.take() | new)
    }

    /// What it has by itself again. The copy goes, never the person's file.
    pub fn take_out(&mut self, whose: Whose) {
        match whose {
            Whose::Friend => self.friend.drop_it(self.folder.as_deref()),
            Whose::Phone => self.phone.drop_it(self.folder.as_deref()),
            Whose::Hat(i) => self.things[i.min(PLACES - 1)].drop_it(self.folder.as_deref()),
            Whose::Catch(i) => self.catch[i.min(PLACES - 1)].drop_it(self.folder.as_deref()),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use super::Whose::Friend as F;
    use orbiters_character::acts::act;
    use std::time::Duration;

    pub fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("orbiters-home-{name}-{}", uuid::Uuid::new_v4()))
    }

    /// A model of one's own: a small pyramid.
    pub fn model(folder: &Path) -> PathBuf {
        std::fs::create_dir_all(folder).unwrap();
        let path = folder.join("Teddy.obj");
        std::fs::write(&path, "v -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nv 0 3 0\nf 1 2 3 4\nf 1 5 2\nf 2 5 3\nf 3 5 4\nf 4 5 1\n").unwrap();
        path
    }

    pub fn until(what: impl FnMut() -> bool) -> bool {
        let mut what = what;
        (0..1000).any(|_| {
            what() || {
                std::thread::sleep(Duration::from_millis(5));
                false
            }
        })
    }

    fn again(folder: &Path) -> Own {
        let mut own = Own::default();
        own.found(folder.to_path_buf(), read(folder));
        own
    }

    /// Drawn, it is there the next time; drawn over quickly, the last one is; back to its own, the file is gone.
    #[test]
    fn a_drawing_is_kept_until_it_is_taken_back() {
        let dir = folder("drawing");
        let mut own = again(&dir);
        assert!(own.known && own.strokes().is_empty() && own.extras().drawing.is_none() && !dir.exists());
        for n in 1..=5 {
            own.draw(vec![vec![[0.1, 0.1], [0.1 * n as f32, 0.9]]]);
        }
        assert!(until(|| again(&dir).strokes() == &vec![vec![[0.1, 0.1], [0.5, 0.9]]]));
        assert_eq!(again(&dir).extras().mark(act("hello-in-there").unwrap()), own.extras().mark(act("hello-in-there").unwrap()));
        own.draw(vec![]);
        assert!(until(|| !dir.join(DRAWING).exists()) && !own.drawing_unsaved());
        // One nobody could draw is as none.
        for spoilt in ["[[[0.1", "[[]]", "{}"] {
            std::fs::write(dir.join(DRAWING), spoilt).unwrap();
            assert!(again(&dir).strokes().is_empty(), "{spoilt}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model is held from a copy, whatever becomes of its file; one that cannot be read leaves who was held; the shark comes back.
    #[test]
    fn a_friend_is_kept_as_a_copy_and_a_bad_file_changes_nothing() {
        let dir = folder("friend");
        let theirs = model(&dir.join("theirs"));
        let ctx = egui::Context::default();
        let mut own = again(&dir);
        let mark = |o: &Own| o.extras().mark(act("best-friend").unwrap());
        assert_eq!((own.name(F), mark(&own)), (None, 0));
        own.bring(&ctx, F, theirs.clone());
        assert_eq!(own.coming(F), Some("Teddy.obj"));
        assert!(until(|| own.take()));
        assert_eq!((own.name(F), own.coming(F), own.why_not(F), own.unsaved(F)), (Some("Teddy.obj"), None, None, false));
        std::fs::remove_file(&theirs).unwrap();
        let next = again(&dir);
        assert!(next.name(F) == Some("Teddy.obj") && mark(&next) == mark(&own) && mark(&own) != 0);
        assert!(kept::read(&dir.join(FRIEND)).is_ok());
        for (path, why) in [(theirs, Unreadable::Gone), (dir.join(FRIEND), Unreadable::Kind)] {
            own.bring(&ctx, F, path);
            assert!(until(|| own.take() || own.coming(F).is_none()));
            assert_eq!((own.why_not(F), own.name(F)), (Some(why), Some("Teddy.obj")));
        }
        own.take_out(F);
        assert_eq!((own.name(F), own.why_not(F), mark(&own)), (None, None, 0));
        assert!(until(|| !dir.join(FRIEND).exists()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where it cannot be written, it shows all the same, and that it is not kept is known.
    #[test]
    fn what_cannot_be_kept_shows_and_says_so() {
        let dir = folder("full");
        let theirs = model(&dir.join("theirs"));
        // (A file where its folder would be.)
        std::fs::write(dir.join("taken"), "").unwrap();
        let mut own = Own::default();
        own.found(dir.join("taken").join("home"), Found::default());
        own.draw(vec![vec![[0.1, 0.1], [0.9, 0.9]]]);
        assert!(until(|| own.drawing_unsaved()) && own.extras().drawing.is_some());
        own.bring(&egui::Context::default(), F, theirs);
        assert!(until(|| own.take()));
        assert!(own.unsaved(F) && own.name(F) == Some("Teddy.obj"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The picture on its phone fills the screen with its middle, is there the next time without its file, and is gone when it is taken
    /// back; a file that is no picture changes nothing.
    #[test]
    fn the_phone_keeps_its_picture() {
        let dir = folder("phone");
        std::fs::create_dir_all(&dir).unwrap();
        // Wide, with another colour at its two ends, which are cut away.
        let theirs = dir.join("Holiday.png");
        image::RgbImage::from_fn(900, 300, |x, _| image::Rgb(if (300..600).contains(&x) { [20, 180, 60] } else { [250, 0, 0] })).save(&theirs).unwrap();
        let ctx = egui::Context::default();
        let mut own = again(&dir);
        let mark = |o: &Own| o.extras().mark(act("eyes-on-phone").unwrap());
        assert!(picture(&theirs).unwrap().pixels().all(|p| p.0[1] > 170 && p.0[0] < 30), "its middle, edge to edge");
        own.bring(&ctx, Whose::Phone, theirs.clone());
        assert!(until(|| own.take()));
        std::fs::remove_file(&theirs).unwrap();
        let next = again(&dir);
        assert!(next.name(Whose::Phone) == Some("Holiday.png") && mark(&next) == mark(&own) && mark(&own) != 0);
        std::fs::write(&theirs, "no picture").unwrap();
        own.bring(&ctx, Whose::Phone, theirs);
        assert!(until(|| own.take() || own.coming(Whose::Phone).is_none()));
        assert_eq!((own.why_not(Whose::Phone), own.name(Whose::Phone)), (Some(Unreadable::Broken), Some("Holiday.png")));
        own.take_out(Whose::Phone);
        assert!(until(|| !dir.join(PHONE).exists()) && mark(&own) == 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Three places of the hat and three on the hook, each its own: what is in one stays whatever becomes of the others, and is there
    /// the next time.
    #[test]
    fn the_hat_and_the_hook_keep_each_of_their_models() {
        let dir = folder("hat");
        let theirs = model(&dir.join("theirs"));
        let ctx = egui::Context::default();
        let mut own = again(&dir);
        let mark = |o: &Own| o.extras().mark(act("magic-hat").unwrap());
        assert_eq!(mark(&own), 0);
        for i in [0, 2] {
            own.bring(&ctx, Whose::Hat(i), theirs.clone());
        }
        assert!(until(|| {
            own.take();
            [0, 2].iter().all(|i| own.coming(Whose::Hat(*i)).is_none())
        }));
        let names = |o: &Own| [0, 1, 2].map(|i| o.name(Whose::Hat(i)).is_some());
        assert_eq!((names(&own), own.name(F)), ([true, false, true], None));
        own.bring(&ctx, Whose::Catch(0), theirs);
        assert!(until(|| own.take()));
        let next = again(&dir);
        assert!(next.name(Whose::Catch(0)).is_some() && next.extras().mark(act("pond-angler").unwrap()) != 0);
        assert!(names(&next) == [true, false, true] && mark(&next) == mark(&own) && mark(&own) != 0);
        own.take_out(Whose::Hat(0));
        assert!(until(|| !dir.join(THINGS[0]).exists()) && dir.join(THINGS[2]).exists());
        assert_eq!((names(&own), own.name(Whose::Catch(0)).is_some()), ([false, false, true], true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
