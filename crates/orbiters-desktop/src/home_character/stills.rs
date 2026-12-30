//! The gallery's pictures: the person's own avatar in the telling moment of each animation (`orbiters_character::acts::Still`), in
//! the window's light. A worker draws them one after another with what the character on Home is made of, so that nothing of it waits,
//! and keeps them on the disk; the next time they are there at once. While the gallery is closed nothing of them is in memory.

use super::view::Twin;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use orbiters_character::acts::{Act, ACTS, STILLS};
use orbiters_character::extras::{Extras, Ready};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One's size in pixels: a card is at most about two hundred points wide.
pub const SIZE: [usize; 2] = [320, 400];
/// In the app's cache folder.
pub const FOLDER: &str = "home-stills"; // (`controller/cleanable.rs` empties it by its name.)
/// Sets (an avatar as it was saved, in one look) kept on the disk; the one not seen for longest goes first.
const SETS: usize = 8;
/// Between two of them the graphics card is the window's and the game's.
const REST: Duration = Duration::from_millis(12);

/// What the pictures depend on, besides the animation: another is another set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Of<'a> {
    pub avatar: &'a str,
    /// The files it was read from.
    pub files: u64,
    /// The window's look: its light is on them.
    pub look: &'a str,
}

impl Of<'_> {
    fn set(&self) -> String {
        let mut h = Sha256::new();
        for part in [self.avatar, &self.files.to_string(), self.look, &STILLS.to_string()] {
            h.update(part.len().to_le_bytes());
            h.update(part);
        }
        h.finalize()[..12].iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// One's file in its set: its moment and what the person chose for it are in its name.
fn file(act: &Act, extras: &Extras) -> String {
    let s = act.still;
    let mut h = Sha256::new();
    [s.at, s.x, s.low, s.high].iter().for_each(|x| h.update(x.to_le_bytes()));
    h.update(extras.mark(act).to_le_bytes());
    let mark: String = h.finalize()[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{mark}.png", act.id)
}

/// Those of one avatar in one look, while the gallery is open.
pub struct Stills {
    set: String,
    choice: u32,
    pictures: Vec<Option<TextureHandle>>,
    coming: Receiver<(usize, ColorImage)>,
    stop: Arc<AtomicBool>,
}

impl Drop for Stills {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Stills {
    pub fn is_of(&self, of: &Of, choice: u32) -> bool {
        self.choice == choice && self.set == of.set()
    }

    /// Begins with those on the disk, then draws the others. `before`: what is shown until then, of the same avatar in the same look.
    pub fn new(ctx: &Context, of: &Of, choice: u32, twin: Twin, at_once: bool, before: Option<Self>) -> Self {
        let (tx, coming) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let set = of.set();
        let pictures = before.filter(|b| b.set == set).map_or_else(|| vec![None; ACTS.len()], |mut b| std::mem::take(&mut b.pictures));
        let root = orbiters_core::paths::cache_dir().join(FOLDER);
        let (folder, ctx, stopped) = (root.join(&set), ctx.clone(), stop.clone());
        let work = move || {
            let mut send = |i: usize, image: ColorImage| {
                let _ = tx.send((i, image));
                ctx.request_repaint();
            };
            make(&folder, twin, &stopped, &mut send);
            prune(&root, SETS);
        };
        if at_once {
            work();
        } else if let Err(e) = std::thread::Builder::new().name("home-character-stills".into()).spawn(work) {
            log_info!("home character: no pictures of the animations: {why}", why = e); // i18n: not shown (the log)
        }
        Self { set, choice, pictures, coming, stop }
    }

    /// Those that came since the last frame, two at most: each is a copy to the graphics card.
    pub fn take(&mut self, ctx: &Context) {
        for (i, image) in self.coming.try_iter().take(2) {
            self.pictures[i] = Some(ctx.load_texture("home-still", image, TextureOptions::LINEAR));
        }
        if self.pictures.iter().any(Option::is_none) {
            // (What is still in the channel; the worker asks for a frame with each it sends.)
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    pub fn picture(&self, id: &str) -> Option<&TextureHandle> {
        ACTS.iter().position(|a| a.id == id).and_then(|i| self.pictures[i].as_ref())
    }
}

fn make(folder: &Path, twin: Twin, stop: &AtomicBool, send: &mut dyn FnMut(usize, ColorImage)) {
    let began = Instant::now();
    let mut missing = vec![];
    for (i, act) in ACTS.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match read(&folder.join(file(act, &twin.extras))) {
            Some(image) => send(i, image),
            None => missing.push((i, act)),
        }
    }
    let (kept, count) = (began.elapsed(), missing.len());
    if missing.is_empty() {
        return;
    }
    let _ = std::fs::create_dir_all(folder);
    let (device, queue) = (&twin.gpu.device, &twin.gpu.queue);
    let (mut stage, mut player, mut bytes) = (twin.stage, twin.player, 0);
    for (i, act) in missing {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        twin.pipes.ready_for(device, act);
        player.play_ready(act, Ready::new(act, &twin.extras));
        let Some(pixels) = stage.still(device, queue, &mut player, &twin.light, SIZE.map(|s| s as u32)) else { return };
        let path = folder.join(file(act, &twin.extras));
        // (Whole or not at all: never half a picture under its name.)
        let part = path.with_extension("part");
        if image::save_buffer_with_format(&part, &pixels, SIZE[0] as u32, SIZE[1] as u32, image::ExtendedColorType::Rgba8, image::ImageFormat::Png).is_ok() && std::fs::rename(&part, &path).is_ok() {
            bytes += path.metadata().map_or(0, |m| m.len());
        }
        send(i, ColorImage::from_rgba_premultiplied(SIZE, &pixels));
        std::thread::sleep(REST);
    }
    log_info!("home character: {count} pictures of its animations in {ms} ms ({kept} ms for those kept), {kb} KB", count = count, ms = began.elapsed().as_millis(), kept = kept.as_millis(), kb = bytes >> 10); // i18n: not shown (the log)
}

/// Their colours are times their alpha, in the file too: it is nobody's picture but ours.
fn read(path: &Path) -> Option<ColorImage> {
    let image = image::load_from_memory_with_format(&std::fs::read(path).ok()?, image::ImageFormat::Png).ok()?.into_rgba8();
    (image.dimensions() == (SIZE[0] as u32, SIZE[1] as u32)).then(|| ColorImage::from_rgba_premultiplied(SIZE, &image))
}

/// Keeps the sets drawn last.
fn prune(root: &Path, most: usize) {
    let mut sets: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    sets.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in sets.into_iter().skip(most) {
        let _ = std::fs::remove_dir_all(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_avatar_look_moment_or_choice_is_another_picture() {
        let of = Of { avatar: "avtr_1", files: 3, look: "glass" };
        assert_eq!(of.set(), of.set());
        for other in [Of { avatar: "avtr_2", ..of }, Of { files: 4, ..of }, Of { look: "retro", ..of }] {
            assert_ne!(other.set(), of.set(), "{other:?}");
        }
        let own = Extras { drawing: orbiters_character::extras::Drawing::new(&[vec![[0.1, 0.1], [0.9, 0.9]]]).map(Arc::new), ..Extras::default() };
        let act = |id| orbiters_character::acts::act(id).unwrap();
        assert_ne!(file(act("hello-in-there"), &own), file(act("hello-in-there"), &Extras::default()));
        assert_eq!(file(act("first-sip"), &own), file(act("first-sip"), &Extras::default()), "it has nothing to do with that one");
    }

    #[test]
    fn a_picture_comes_back_as_it_was_and_old_sets_go() {
        let root = orbiters_core::paths::cache_dir().join("home-stills-test");
        let pixels: Vec<u8> = (0..SIZE[0] * SIZE[1]).flat_map(|i| [(i % 100) as u8, 10, 20, 100]).collect();
        for n in 0..4 {
            let dir = root.join(format!("set-{n}"));
            std::fs::create_dir_all(&dir).unwrap();
            image::save_buffer_with_format(dir.join("a.png"), &pixels, SIZE[0] as u32, SIZE[1] as u32, image::ExtendedColorType::Rgba8, image::ImageFormat::Png).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        let back = read(&root.join("set-3/a.png")).unwrap();
        assert_eq!(back.pixels[7], egui::Color32::from_rgba_premultiplied(7, 10, 20, 100));
        std::fs::write(root.join("set-3/b.png"), b"not a picture").unwrap();
        assert!(read(&root.join("set-3/b.png")).is_none() && read(&root.join("none.png")).is_none());
        prune(&root, 2);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        assert!(root.join("set-3").exists() && root.join("set-2").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
