//! What the person made theirs in two of the animations: the drawing it draws on the glass ("Hello in there") and the model it
//! holds ("Best friend"). Both are kept in a folder of their own on this computer (`orbiters_core::paths::home_dir`), never among
//! the settings, which may follow the person to another one. Files are read and written on workers.

use orbiters_character::acts::Plush;
use orbiters_character::extras::{Drawing, Extras, Friend};
use orbiters_character::kept::{self, About};
use orbiters_character::model_file::{self, Unreadable};
use orbiters_core::locks::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// Lines from (0, 0), the top left, to (1, 1), as [`Drawing::new`] takes them.
pub type Strokes = Vec<Vec<[f32; 2]>>;

const DRAWING: &str = "drawing.json";
const FRIEND: &str = "friend.model";

/// What the folder holds.
#[derive(Default)]
pub struct Found {
    strokes: Strokes,
    friend: Option<About>,
}

/// Reads it, on the worker that reads the avatar. A file that is not what it should be is as none.
pub fn read(folder: &Path) -> Found {
    let strokes = std::fs::read(folder.join(DRAWING)).ok().and_then(|b| serde_json::from_slice::<Strokes>(&b).ok()).unwrap_or_default();
    Found { strokes: if Drawing::new(&strokes).is_some() { strokes } else { vec![] }, friend: kept::about(&folder.join(FRIEND)) }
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

/// A model a worker read.
type Brought = Result<(About, Friend), Unreadable>;

#[derive(Default)]
pub struct Own {
    /// Where it is kept. None: it is only for now (the screenshot review, a developer's character).
    folder: Option<PathBuf>,
    /// The folder was looked into.
    pub known: bool,
    strokes: Strokes,
    friend: Option<(About, Friend)>,
    drawings: Keeper,
    friends: Keeper,
    /// On its way: the file's name, and what the worker says.
    coming: Option<(String, Receiver<Brought>)>,
    /// Why the last one chosen is not held.
    why_not: Option<Unreadable>,
}

/// The friend that is kept there, read when it is to be seen.
fn kept_friend(path: PathBuf, about: &About) -> Friend {
    let mark = about.mark;
    Friend::new(mark, move || match kept::read(&path) {
        // (Another one may have taken its place since.)
        Ok((is, mesh)) => (is.mark == mark).then(|| Arc::new(Plush::new(&mesh))),
        Err(e) => {
            log_info!("home character: the person's own model was not read again: {why}", why = format!("{e:#}")); // i18n: not shown (the log)
            None
        }
    })
}

impl Own {
    /// What was found in the folder it is kept in.
    pub fn found(&mut self, folder: PathBuf, found: Found) {
        self.friend = found.friend.map(|about| {
            let friend = kept_friend(folder.join(FRIEND), &about);
            (about, friend)
        });
        (self.strokes, self.folder, self.known) = (found.strokes, Some(folder), true);
    }

    pub fn extras(&self) -> Extras {
        Extras { drawing: Drawing::new(&self.strokes).map(Arc::new), plush: self.friend.as_ref().map(|f| f.1.clone()) }
    }

    /// What it draws; nothing: its own drawings.
    pub fn strokes(&self) -> &Strokes {
        &self.strokes
    }

    /// The file whose model it holds; none: the shark.
    pub fn friend(&self) -> Option<&str> {
        self.friend.as_ref().map(|f| f.0.name.as_str())
    }

    /// The file being read now.
    pub fn coming(&self) -> Option<&str> {
        self.coming.as_ref().map(|c| c.0.as_str())
    }

    pub fn why_not(&self) -> Option<Unreadable> {
        self.why_not
    }

    /// What was drawn, or chosen, is not on the disk: it is gone once N4N0 closes.
    pub fn drawing_unsaved(&self) -> bool {
        self.drawings.failed.load(Ordering::Acquire)
    }
    pub fn friend_unsaved(&self) -> bool {
        self.friends.failed.load(Ordering::Acquire)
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
    /// if it cannot be read, who it holds stays.
    pub fn bring(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.why_not = None;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (tx, rx) = channel();
        let (ctx, of, keeper, turn) = (ctx.clone(), name.clone(), self.friends.clone(), self.friends.turn());
        let to = self.folder.as_ref().map(|f| f.join(FRIEND));
        let began = orbiters_core::threads::start("home-character-model", move || {
            // (Whatever is in the file, the answer is one of these; a fault in what reads it is no reason to go down.)
            let brought = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let mesh = model_file::read(&path)?;
                let plush = Arc::new(Plush::new(&mesh));
                let about = About { name: of, mark: plush.mark() };
                let kept = to.filter(|to| {
                    keeper.write(turn, || put(to, &kept::write(&mesh, &about).map_err(std::io::Error::other)?))
                });
                let friend = kept.map_or_else(|| plush.into(), |at| kept_friend(at, &about));
                Ok((about, friend))
            }));
            let _ = tx.send(brought.unwrap_or(Err(Unreadable::Broken)));
            ctx.request_repaint();
        });
        if began {
            self.coming = Some((name, rx));
        }
    }

    /// What the worker brought, once a frame. True: it holds another one now.
    pub fn take(&mut self) -> bool {
        let Some((_, rx)) = &self.coming else { return false };
        let brought = match rx.try_recv() {
            Ok(brought) => brought,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(Unreadable::Broken),
        };
        self.coming = None;
        match brought {
            Ok(friend) => self.friend = Some(friend),
            Err(why) => self.why_not = Some(why),
        }
        self.why_not.is_none()
    }

    /// The shark again. The copy goes, never the person's file.
    pub fn shark(&mut self) {
        (self.friend, self.coming, self.why_not) = (None, None, None);
        if let Some(path) = self.folder.as_ref().map(|f| f.join(FRIEND)) {
            self.friends.later(move || gone(&path));
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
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
        assert_eq!((own.friend(), mark(&own)), (None, 0));
        own.bring(&ctx, theirs.clone());
        assert_eq!(own.coming(), Some("Teddy.obj"));
        assert!(until(|| own.take()));
        assert_eq!((own.friend(), own.coming(), own.why_not(), own.friend_unsaved()), (Some("Teddy.obj"), None, None, false));
        std::fs::remove_file(&theirs).unwrap();
        let next = again(&dir);
        assert!(next.friend() == Some("Teddy.obj") && mark(&next) == mark(&own) && mark(&own) != 0);
        assert!(kept::read(&dir.join(FRIEND)).is_ok());
        for (path, why) in [(theirs, Unreadable::Gone), (dir.join(FRIEND), Unreadable::Kind)] {
            own.bring(&ctx, path);
            assert!(until(|| own.take() || own.coming().is_none()));
            assert_eq!((own.why_not(), own.friend()), (Some(why), Some("Teddy.obj")));
        }
        own.shark();
        assert_eq!((own.friend(), own.why_not(), mark(&own)), (None, None, 0));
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
        own.bring(&egui::Context::default(), theirs);
        assert!(until(|| own.take()));
        assert!(own.friend_unsaved() && own.friend() == Some("Teddy.obj"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
