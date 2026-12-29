//! The character's picture in its place while a game runs: a worker draws the telling moment of its animation once, lets everything of
//! the 3D one go (graphics memory included) and keeps that one picture, in memory and on the disk. N4N0 opened while the game runs
//! has it from there: nothing of an avatar is read then.

use super::view::{Lane, Parts};
use egui::{pos2, vec2, ColorImage, Context, Rect, TextureHandle, TextureOptions};
use orbiters_character::extras::Ready;
use orbiters_character::stage::Shot;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// In the app's cache folder.
pub const FOLDER: &str = "home-standing"; // (`controller/cleanable.rs` empties it by its name.)
/// Avatars whose picture is kept; the one not seen for longest goes first.
const MOST: usize = 40;
/// The picture's sides and where the ground is in it, in the character's heights: room for ears, a tail and what it holds.
const WIDE: f32 = 1.1;
const HIGH: f32 = 1.3;
const GROUND: f32 = 1.2;
/// The tallest a character is drawn in it, pixels.
const TALLEST: f32 = 1100.0;

fn file(avatar: &str) -> PathBuf {
    // (The number: those kept before some parts started off are not shown again.)
    let name: String = Sha256::digest(format!("{avatar} 2"))[..12].iter().map(|b| format!("{b:02x}")).collect();
    orbiters_core::paths::cache_dir().join(FOLDER).join(format!("{name}.png"))
}

/// On its way, or there.
pub struct Standing {
    pub avatar: String,
    texture: Option<TextureHandle>,
    coming: Option<Receiver<ColorImage>>,
}

impl Standing {
    /// The one kept of this avatar, read on a worker.
    pub fn kept(ctx: &Context, avatar: &str, at_once: bool) -> Self {
        let of = file(avatar);
        Self::by(ctx, avatar, at_once, move || read(&of))
    }

    /// One of the character these are the parts of, which are gone afterwards; `tall`: its height in pixels.
    pub fn of(ctx: &Context, avatar: &str, parts: Parts, tall: f32, at_once: bool) -> Self {
        let to = file(avatar);
        Self::by(ctx, avatar, at_once, move || {
            let image = take(parts, tall)?;
            keep(&to, &image);
            Some(image)
        })
    }

    fn by(ctx: &Context, avatar: &str, at_once: bool, work: impl FnOnce() -> Option<ColorImage> + Send + 'static) -> Self {
        let (tx, coming) = channel();
        let of = ctx.clone();
        let work = move || {
            if let Some(image) = work() {
                let _ = tx.send(image);
            }
            of.request_repaint();
        };
        if at_once {
            work();
        } else {
            orbiters_core::threads::start("home-character-rest", work);
        }
        Self { avatar: avatar.into(), texture: None, coming: Some(coming) }
    }

    /// What the worker sent, once a frame.
    pub fn take(&mut self, ctx: &Context) {
        match self.coming.as_ref().map(Receiver::try_recv) {
            Some(Ok(image)) => {
                self.texture = Some(ctx.load_texture("home-standing", image, TextureOptions::LINEAR));
                self.coming = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.coming = None,
            _ => {}
        }
    }

    pub fn there(&self) -> bool {
        self.texture.is_some()
    }
    /// It is not known yet whether there is one.
    pub fn coming(&self) -> bool {
        self.coming.is_some()
    }

    pub fn paint(&self, painter: &egui::Painter, page: Rect, lane: Lane) {
        let Some(t) = &self.texture else { return };
        let mid = (lane.left + lane.right) * 0.5;
        let rect = Rect::from_min_size(pos2(mid - WIDE * 0.5 * lane.height, lane.floor - GROUND * lane.height), vec2(WIDE, HIGH) * lane.height);
        painter.with_clip_rect(page.intersect(painter.clip_rect())).image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
    }
}

fn take(mut p: Parts, tall: f32) -> Option<ColorImage> {
    let tall = tall.clamp(64.0, TALLEST);
    let size = [(WIDE * tall) as usize, (HIGH * tall) as usize];
    let act = p.player.act();
    p.pipes.ready_for(&p.gpu.device, act);
    p.player.play_ready(act, Ready::new(act, &p.extras));
    p.player.seek(act.still.at);
    let shot = Shot { page: size.map(|s| s as f32), x: size[0] as f32 * 0.5, floor: GROUND * tall, tall };
    let pixels = p.stage.taken(&p.gpu.device, &p.gpu.queue, &p.player, &p.light, &shot)?;
    Some(ColorImage::from_rgba_premultiplied(size, &pixels))
}

/// Its colours are times their alpha, in the file too: it is nobody's picture but ours.
fn keep(to: &Path, image: &ColorImage) {
    let Some(folder) = to.parent() else { return };
    let _ = std::fs::create_dir_all(folder);
    let part = to.with_extension("part");
    let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
    if image::save_buffer_with_format(&part, &bytes, image.size[0] as u32, image.size[1] as u32, image::ExtendedColorType::Rgba8, image::ImageFormat::Png).is_ok() {
        let _ = std::fs::rename(&part, to);
    }
    let mut all: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    all.into_iter().skip(MOST).for_each(|(_, old)| drop(std::fs::remove_file(old)));
}

fn read(path: &Path) -> Option<ColorImage> {
    let image = image::load_from_memory_with_format(&std::fs::read(path).ok()?, image::ImageFormat::Png).ok()?.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    (size[1] as f32 <= HIGH * TALLEST + 1.0).then(|| ColorImage::from_rgba_premultiplied(size, &image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_kept_comes_back_for_its_avatar_alone() {
        let ctx = Context::default();
        let avatar = format!("avtr_{}", uuid::Uuid::new_v4());
        let mut none = Standing::kept(&ctx, &avatar, true);
        none.take(&ctx);
        assert!(!none.there() && !none.coming());
        let image = ColorImage::filled([44, 52], egui::Color32::from_rgba_premultiplied(9, 10, 20, 100));
        keep(&file(&avatar), &image);
        assert_eq!(read(&file(&avatar)).unwrap(), image);
        let mut there = Standing::kept(&ctx, &avatar, true);
        there.take(&ctx);
        assert!(there.there());
        std::fs::write(file(&avatar), b"no picture").unwrap();
        assert!(read(&file(&avatar)).is_none());
        let _ = std::fs::remove_file(file(&avatar));
    }
}
