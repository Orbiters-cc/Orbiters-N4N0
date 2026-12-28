//! The window full screen for a video: the window's own full screen, borderless, asked for as it opens and given back as it ends, however
//! it ends (Escape, the button, the viewer closed, the page left). A window that was full screen before stays it.

use egui::{Context, ViewportCommand};

/// How long the controls stay with no move of the pointer while the video plays (seconds).
const STAY: f64 = 2.4;

pub struct FullScreen {
    ctx: Context,
    /// We asked for it: ours to give back.
    ours: bool,
    /// It was maximised, and is again afterwards. Windows' own full screen of a maximised window leaves the taskbar's strip black and
    /// keeps the screen's size when it ends (seen 28 December), so it is not maximised meanwhile.
    maximized: bool,
    /// The window was seen full screen since.
    seen: bool,
    moved: f64,
}

impl FullScreen {
    pub fn enter(ctx: &Context) -> Self {
        let already = is_full(ctx);
        let maximized = cfg!(windows) && !already && ctx.input(|i| i.viewport().maximized == Some(true));
        if maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }
        if !already {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
        Self { ctx: ctx.clone(), ours: !already, maximized, seen: already, moved: ctx.input(|i| i.time) }
    }

    /// The person left the window's full screen another way (the system's own key, its green button): the video follows.
    pub fn left(&mut self) -> bool {
        let full = is_full(&self.ctx);
        self.seen |= full;
        self.seen && !full
    }

    /// Whether the controls show: the pointer moved or a key was pressed a moment ago, the video is paused, or `held` (the pointer is on them).
    pub fn controls(&mut self, playing: bool, held: bool) -> bool {
        let (now, used) = self.ctx.input(|i| (i.time, i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))));
        if used || held || !playing {
            self.moved = now;
        }
        let left = STAY - (now - self.moved);
        if left > 0.0 && playing {
            self.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        left > 0.0
    }
}

impl Drop for FullScreen {
    fn drop(&mut self) {
        if self.ours {
            self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            if self.maximized {
                self.ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
            self.ctx.request_repaint();
        }
    }
}

fn is_full(ctx: &Context) -> bool {
    ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(ctx: &Context, time: f64, full: bool, mut f: impl FnMut(&Context)) -> Vec<ViewportCommand> {
        let mut input = egui::RawInput { time: Some(time), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().fullscreen = Some(full);
        let mut out = ctx.run_ui(input, |ui| f(ui.ctx()));
        out.textures_delta.clear();
        out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default()
    }

    /// The window's full screen is asked for and given back once, also when the viewer just goes; one that was there before is left alone.
    #[test]
    fn the_windows_full_screen_is_given_back_only_when_it_was_asked_for() {
        for already in [false, true] {
            let ctx = Context::default();
            let mut full = None;
            let asked = pass(&ctx, 0.0, already, |ctx| full = Some(FullScreen::enter(ctx)));
            assert_eq!(asked.contains(&ViewportCommand::Fullscreen(true)), !already);
            // Not full screen yet (the system takes a moment): not taken for having been left.
            pass(&ctx, 0.1, already, |_| assert!(!full.as_mut().unwrap().left()));
            pass(&ctx, 0.2, true, |_| assert!(!full.as_mut().unwrap().left()));
            let given = pass(&ctx, 0.3, true, |_| full = None);
            assert_eq!(given.contains(&ViewportCommand::Fullscreen(false)), !already);
        }
    }

    /// On Windows a maximised window stops being it before it goes full screen, and is it again after: in this order, or it ends wrong.
    #[cfg(windows)]
    #[test]
    fn a_maximised_window_is_maximised_again_after() {
        let run = |ctx: &Context, time: f64, full: bool, maximized: bool, f: &mut dyn FnMut(&Context)| {
            let mut input = egui::RawInput { time: Some(time), ..Default::default() };
            let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            (window.fullscreen, window.maximized) = (Some(full), Some(maximized));
            let mut out = ctx.run_ui(input, |ui| f(ui.ctx()));
            out.textures_delta.clear();
            let mut commands = out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default();
            // (egui says the theme beside them in its first pass.)
            commands.retain(|c| matches!(c, ViewportCommand::Maximized(_) | ViewportCommand::Fullscreen(_)));
            commands
        };
        let ctx = Context::default();
        let mut full = None;
        let asked = run(&ctx, 0.0, false, true, &mut |ctx| full = Some(FullScreen::enter(ctx)));
        assert_eq!(asked, [ViewportCommand::Maximized(false), ViewportCommand::Fullscreen(true)]);
        let given = run(&ctx, 0.5, true, false, &mut |_| full = None);
        assert_eq!(given, [ViewportCommand::Fullscreen(false), ViewportCommand::Maximized(true)]);
    }

    #[test]
    fn the_controls_go_while_it_plays_and_stay_while_it_is_paused() {
        let ctx = Context::default();
        let mut full = None;
        pass(&ctx, 0.0, true, |ctx| full = Some(FullScreen::enter(ctx)));
        let full = full.as_mut().unwrap();
        let mut shown = |t: f64, playing: bool| {
            let mut on = false;
            pass(&ctx, t, true, |_| on = full.controls(playing, false));
            on
        };
        assert!(shown(1.0, true) && !shown(4.0, true) && shown(9.0, false) && shown(10.0, true) && !shown(13.0, true));
    }
}
