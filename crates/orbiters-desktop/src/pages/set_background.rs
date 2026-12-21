//! Set as background (batch 1232, B5): a picture or a video of the galleries becomes the person's own background, the
//! custom one of Settings › Appearance, from a card's menu, a picture's window or a video's window. Its file is copied
//! into Orbiters' backgrounds folder as a picture or video chosen there would be (`wallpaper_picture::keep_any`), so the
//! background stays when the capture is moved or deleted; nothing is uploaded. The filter and the blur set there apply
//! to it, and the Appearance setting shows it as the custom background. A toast says it is done, with the way there.
//!
//! A 3D capture goes through its own step first ([`super::capture_background`]), which ends here with the picture or the
//! loop it made.
//!
//! One at a time, for the whole window: what is being kept lives here, not in the page that asked, so a page closed or
//! left meanwhile loses nothing. The app calls [`poll`] every frame.

use super::{Cx, Job};
use orbiters_core::appearance::Background;
use orbiters_i18n::tr;
use orbiters_ui::toast;
use std::path::PathBuf;
use std::sync::Mutex;

/// What is being kept now (a copy into the backgrounds folder): its result, a kept name or why not.
static KEEPING: Mutex<Option<Job<Result<String, String>>>> = Mutex::new(None);

/// Whether one is being kept (its row and buttons wait).
pub fn busy() -> bool {
    KEEPING.lock().map(|k| k.as_ref().is_some_and(Job::running)).unwrap_or(false)
}

/// Keeps a copy of the picture or video at `path` on a thread of its own; once kept, it is the background ([`poll`]).
pub fn start(ctx: &egui::Context, path: PathBuf) {
    let job = Job::spawn(ctx, move || crate::wallpaper_picture::keep_any(&path).map_err(|e| e.to_string()));
    if let Ok(mut k) = KEEPING.lock() {
        *k = Some(job);
    }
}

/// [`start`] with a name already kept (a 3D capture's step made it): the background at once.
pub fn kept(ctx: &egui::Context, name: String) {
    let job = Job::spawn(ctx, move || Ok(name));
    if let Ok(mut k) = KEEPING.lock() {
        *k = Some(job);
    }
}

/// The settings' change that makes the kept `name` the background: the custom one, with that picture or video.
pub fn patch(name: &str) -> serde_json::Value {
    serde_json::json!({ "appearance": { "background": Background::Picture, "picture": name } })
}

fn show_id() -> egui::Id {
    egui::Id::unique("orbiters-set-background-show")
}

/// Whether the toast's "Show" was pressed: the window opens Settings on the background. Taken once.
pub fn take_show(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(show_id())).unwrap_or(false)
}

/// Once a copy is kept: the background now (the one it replaces given back, as Appearance does), and a toast that says
/// so and where it is; or why it could not be.
pub fn poll(ctx: &egui::Context, cx: &mut Cx) {
    let done = {
        let Ok(mut k) = KEEPING.lock() else { return };
        let Some(job) = k.as_mut() else { return };
        let died = job.died();
        match job.take() {
            Some(done) => {
                *k = None;
                done
            }
            None if died => {
                *k = None;
                Err(tr("The picture could not be read.").to_string())
            }
            None => return,
        }
    };
    match done {
        Ok(name) => {
            let before = cx.snap.settings.appearance.picture.clone();
            cx.ctl.patch_settings(patch(&name));
            crate::wallpaper_picture::forget(&before, &name);
            let shown = ctx.clone();
            cx.toasts.push_action(ctx, toast::Kind::Success, tr("It is your background now. Its filter and blur are in Settings, Appearance."), tr("Show"), move || {
                shown.data_mut(|d| d.insert_temp(show_id(), true));
            });
        }
        Err(why) => cx.toasts.push(ctx, toast::Kind::Error, why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A capture set as background: kept as a copy that outlives the file it came from, and the settings' custom
    /// background with that copy; the filter and blur of before kept.
    #[test]
    fn a_capture_set_as_background_is_kept_and_is_the_custom_background() {
        let dir = std::env::temp_dir().join(format!("orbiters-set-background-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("VRChat_2026-12-21_capture.png");
        let mut img = image::RgbaImage::new(64, 48);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x * 4) as u8, (y * 5) as u8, 140, 255]);
        }
        img.save(&from).unwrap();
        let name = crate::wallpaper_picture::keep_any(&from).expect("kept");
        std::fs::remove_file(&from).unwrap();
        let kept = crate::wallpaper_picture::path_of(&name).expect("a kept name");
        assert!(kept.is_file(), "the copy outlives the capture's file");
        let mut settings = orbiters_core::settings::Settings::default();
        settings.appearance.custom.filter_opacity = 0.5;
        let (after, left_out) = settings.patched(&patch(&name));
        assert!(left_out.is_empty(), "{left_out:?}");
        assert_eq!(after.appearance.background, Background::Picture);
        assert_eq!(after.appearance.picture, name);
        assert_eq!(after.appearance.custom.filter_opacity, 0.5, "the filter set before stays");
        let _ = std::fs::remove_file(kept);
        let _ = std::fs::remove_dir_all(dir);
    }
}
