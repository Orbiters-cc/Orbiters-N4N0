//! A background behind a whole window, with the rules of when it may move: the app's window lays the scene chosen in
//! Settings, Appearance through it (`orbiters-desktop`'s `appearance::Wallpaper`), and the setup lays Orbiters - N4N0's own
//! ([`crate::own_look`]) through it, so that both move, rest and stand still alike.

use super::{paint, tidy, Backdrop, Fire, Laid, Scene, Time, Touching};
use crate::{anim, theme};
use egui::{Id, Painter, Rect};

/// What decides whether a background moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    /// The settings' switches.
    pub animate: bool,
    pub while_playing: bool,
    /// Reduced motion, the app's or the system's ([`system_reduces_motion`]).
    pub reduced: bool,
    /// The window is in front, to be seen (not minimised, not hidden).
    pub focused: bool,
    /// VRChat or SteamVR runs.
    pub playing: bool,
    /// Nobody touched the window for a while ([`anim::REST_AFTER`]).
    pub resting: bool,
}

impl Motion {
    /// It never moves: it shows its still frame.
    pub fn still(&self) -> bool {
        self.reduced || !self.animate
    }

    pub fn moves(&self) -> bool {
        !self.still() && self.focused && !self.resting && (!self.playing || self.while_playing)
    }
}

/// Whether the system asks for less motion (Windows' Animation effects off, a Mac's Reduce motion on). Read at most every five seconds.
pub fn system_reduces_motion() -> bool {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static READ: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    if cfg!(test) {
        return false;
    }
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    match *read {
        Some((at, reduced)) if at.elapsed() < Duration::from_secs(5) => reduced,
        _ => {
            let reduced = read_system_motion();
            *read = Some((Instant::now(), reduced));
            reduced
        }
    }
}

#[cfg(windows)]
fn read_system_motion() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut animates = windows::core::BOOL(1);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through the pointer given, which lives past the call.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut animates).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    read.is_ok() && !animates.as_bool()
}

#[cfg(target_os = "macos")]
fn read_system_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read_system_motion() -> bool {
    false
}

/// How long one background takes to come over another (the website's).
pub const CROSSFADE: f64 = 0.6;
/// How fast a scene gets going or comes to rest, instead of stopping dead.
const EASE: f64 = 0.35;
/// A scene that never got to move shows itself as it is by then: some draw themselves in over their first seconds.
pub const SHOWN_BY: f64 = 3.0;

/// Which scene shows and which it came over, and how far each has moved.
#[derive(Default)]
pub struct Stage {
    shown: Option<Layer>,
    leaving: Option<Layer>,
    count: u64,
    /// When it was last painted, and how fast it moves (0 at rest, 1).
    last: Option<f64>,
    speed: f64,
    touching: Touching,
}

struct Layer {
    backdrop: Backdrop,
    veil: f32,
    id: Id,
    since: f64,
    moved: f64,
}

impl Stage {
    /// `scene` shows alone, whole: nothing need be drawn under it.
    pub fn covers(&self, scene: Scene) -> bool {
        scene != Scene::None && self.leaving.is_none() && self.shown.as_ref().is_some_and(|s| s.backdrop.scene == scene)
    }

    /// No scene is coming over another.
    pub fn settled(&self) -> bool {
        self.leaving.is_none()
    }

    /// Settled and standing still.
    pub fn at_rest(&self) -> bool {
        self.speed == 0.0 && self.settled()
    }

    /// The scene shown cannot be drawn yet (its pipelines are being made, batch 1230): it comes in over [`CROSSFADE`]
    /// once it can, rather than all at once.
    pub fn not_drawn_yet(&mut self, now: f64) {
        if let Some(shown) = self.shown.as_mut() {
            shown.since = now;
        }
    }

    /// How far the scene shown has moved, in seconds.
    pub fn moved(&self) -> Option<f64> {
        self.shown.as_ref().map(|s| s.moved)
    }

    /// Paints `wanted` under `veil` over `rect` (the whole window, over its glow). Says whether it moves now; asks for the frames
    /// it needs, at its own rate while it moves and none at rest.
    pub fn paint(&mut self, painter: &Painter, rect: Rect, wanted: Backdrop, veil: f32, motion: Motion) -> bool {
        self.paint_under(painter, rect, wanted, veil, motion, None)
    }

    /// [`Stage::paint`], with fireworks that go through `wanted`'s finish ([`super::goes_through`]).
    pub fn paint_under(&mut self, painter: &Painter, rect: Rect, wanted: Backdrop, veil: f32, motion: Motion, fire: Option<Fire>) -> bool {
        let ctx = painter.ctx();
        let now = anim::time(ctx);
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        self.last = Some(now);
        theme::set_over_background(wanted.scene != Scene::None);

        let fading = if motion.reduced { 0.0 } else { CROSSFADE };
        if self.shown.as_ref().is_none_or(|s| (s.backdrop.scene, s.backdrop.finish) != (wanted.scene, wanted.finish)) {
            self.count += 1;
            // The first is there at once, with the window; the others come over the one before.
            let since = if self.shown.is_none() { now - CROSSFADE } else { now };
            let moved = if motion.moves() { 0.0 } else { SHOWN_BY };
            let next = Layer { backdrop: wanted, veil, id: Id::unique(("orbiters-wallpaper", self.count % 2)), since, moved };
            self.leaving = self.shown.replace(next);
        }
        let Some(shown) = self.shown.as_mut() else { return false };
        // Its colours may change under way (a palette pressed): the scene goes on.
        (shown.backdrop, shown.veil) = (wanted, veil);

        // It eases to rest and off again.
        let moves = motion.moves() && wanted.scene != Scene::None;
        let goal = if moves { 1.0 } else { 0.0 };
        self.speed += (goal - self.speed) * (1.0 - (-dt / EASE).exp());
        if (self.speed - goal).abs() < 0.02 {
            self.speed = goal;
        }
        // Away from the window's eyes it stops at once.
        if !motion.focused || motion.still() || (motion.playing && !motion.while_playing) {
            self.speed = 0.0;
        }
        shown.moved += dt * self.speed;
        if self.speed == 0.0 && !moves {
            shown.moved = shown.moved.max(SHOWN_BY);
        }
        let running = self.speed > 0.0;

        let fade = if fading <= 0.0 { 1.0 } else { ((now - shown.since) / fading).clamp(0.0, 1.0) as f32 };
        // Where the pointer is over the window, for a scene that leans toward it (Aero Shards 2's parallax): only while the
        // window is in front and the person has not asked for less motion.
        let lean = ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|p| motion.focused && !motion.reduced && rect.contains(*p))
            .map_or([0.0; 2], |p| [(p.x - rect.left()) / rect.width().max(1.0) - 0.5, (p.y - rect.top()) / rect.height().max(1.0) - 0.5]);
        let hand = self.touching.follow(ctx, rect, now, moves);
        let time = |l: &Layer| if motion.still() { Time::STILL } else { Time { moved: l.moved, still: false, lean, hand } };
        if let Some(l) = &self.leaving {
            paint(painter, l.id, rect, &l.backdrop, time(l), Laid { fade: 1.0 - anim::ease::out_cubic(fade), veil: l.veil, ..Laid::PAGE });
        }
        if fade >= 1.0 {
            self.leaving = None;
        }
        let laid = Laid { fade: anim::ease::out_cubic(fade), veil, fire, ..Laid::PAGE };
        paint(painter, shown.id, rect, &wanted, time(shown), laid);
        if wanted.scene == Scene::None && self.leaving.is_none() {
            tidy(painter, rect);
        }
        // Coming over another while in front, or the first one coming in (`not_drawn_yet`): frame by frame.
        if (self.leaving.is_some() && motion.focused) || fade < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 / 60.0));
        } else if running {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 / wanted.scene.fps()));
        }
        running
    }
}
