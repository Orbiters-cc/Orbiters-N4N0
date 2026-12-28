//! The hand player in the window: the video at 16:9 and, under it, its controls (play/pause, 10 s back and forward, the
//! timeline, the volume, close), in the look of Photos & captures' video viewer.

use super::{Failure, Phase, Session};
use egui::{pos2, vec2, Align2, Color32, ColorImage, CursorIcon, Id, Rect, Sense, TextureHandle, TextureOptions, Ui};
use orbiters_i18n::{mark, tr};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, IconButton};
use orbiters_ui::{feedback, icons};

/// What the person did with the player this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub closed: bool,
    /// Change design was pressed.
    pub design: bool,
}

/// The picture shown, kept between frames.
#[derive(Default)]
pub struct View {
    texture: Option<TextureHandle>,
    seen: u64,
    /// Where the timeline is being dragged to (seconds), sent when let go and every 200 ms while dragged.
    dragging: Option<f64>,
    last_drag_send: f64,
    /// The video's still picture, shown from the press until its first moving picture.
    still: Option<TextureHandle>,
    /// The avatar worn carries several designs of the player: a button for the next.
    pub designs: bool,
    /// Where the quality picker was drawn last (the test page's scripted press).
    pub quality_at: Option<Rect>,
}

/// Height of the controls under the picture.
pub const CONTROLS_H: f32 = 70.0;

/// A round action of a result's toolbar in the window (YouTube's results, History; the menus' own, drawn the same way): `glyph` in
/// the accent with the accent's ring (`ring`: the row's second action, Play on hand player), or quiet; greyed with a no-entry sign
/// when it `can` not. `says` is its tooltip: what it does, or why it is greyed and what a click does about it.
pub fn round_action(ui: &mut Ui, rect: Rect, id: Id, glyph: &str, ring: bool, can: bool, says: &str) -> egui::Response {
    let resp = ui.interact(rect, id, if can { Sense::click() } else { Sense::hover() });
    let hovered = can && resp.hovered();
    let down = can && resp.is_pointer_button_down_on();
    let p = ui.painter();
    let (c, radius) = (rect.center(), rect.width() / 2.0);
    let fill = if !can {
        theme::white(0.03)
    } else if down {
        theme::white(0.14)
    } else if hovered && ring {
        theme::alpha(theme::accent(), 0.18)
    } else if hovered {
        theme::white(0.09)
    } else {
        theme::white(0.05)
    };
    p.circle_filled(c, radius, fill);
    let edge = if !can {
        theme::white(0.06)
    } else if ring {
        theme::alpha(theme::accent(), if hovered { 1.0 } else { 0.65 })
    } else {
        theme::white(if hovered { 0.3 } else { 0.14 })
    };
    p.circle_stroke(c, radius - 0.5, egui::Stroke::new(if ring && can { 1.5 } else { 1.0 }, edge));
    let ink = if !can { theme::alpha(theme::fg_3(), 0.45) } else if ring { theme::accent() } else { theme::fg() };
    widgets::icon(p, c, glyph, 16.0, ink);
    let resp = if can { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    resp.on_hover_text(says)
}

/// The words for a session that cannot play.
pub fn failure_text(failure: &Failure) -> String {
    use super::resolve::ResolveError as R;
    use orbiters_video::stream::StreamError as S;
    match failure {
        Failure::Video(R::Private) => tr("This video is private.").into(),
        Failure::Video(R::AgeRestricted) => tr("This video is age-restricted: it plays only on YouTube.").into(),
        Failure::Video(R::Region) => tr("This video is not available in your country.").into(),
        Failure::Video(R::Removed) => tr("This video is no longer available.").into(),
        Failure::Video(R::MembersOnly) => tr("This video is for the channel's members only.").into(),
        Failure::Video(R::NotYet) => tr("This video has not started yet.").into(),
        Failure::Video(R::BotCheck) => tr("YouTube asks this computer to sign in to prove it is not a robot. Try again later.").into(),
        Failure::Video(R::Network) => tr("YouTube could not be reached. Check your connection and try again.").into(),
        Failure::Video(R::Tools(_)) => tr("The player could not be readied: the download did not finish. Try again.").into(),
        Failure::Video(R::NotAVideo | R::Other(_)) => tr("This video could not be played.").into(),
        Failure::Stream(S::Network) => tr("The video stopped: YouTube could not be reached.").into(),
        Failure::Stream(S::Decode | S::Unsupported) => tr("This video's format does not play on this computer.").into(),
        Failure::Stream(S::Engine(_) | S::Other(_)) => tr("This video could not be played.").into(),
    }
}

/// `m:ss` or `h:mm:ss`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

impl View {
    /// Draws `session` in `rect` (picture above, controls under it) and acts on the presses.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, session: &mut Session) -> Outcome {
        let mut outcome = Outcome::default();
        session.poll();
        let phase = session.phase();
        let state = session.state();
        if let Some(frame) = session.frame_after(self.seen) {
            self.seen = frame.serial;
            let image = ColorImage::from_rgba_unmultiplied([frame.width as usize, frame.height as usize], &frame.rgba);
            match &mut self.texture {
                Some(t) if t.size() == [frame.width as usize, frame.height as usize] => t.set(image, TextureOptions::LINEAR),
                slot => *slot = Some(ui.ctx().load_texture("hand-player-frame", image, TextureOptions::LINEAR)),
            }
        }

        // The picture.
        let stage = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - CONTROLS_H));
        let painter = ui.painter_at(stage);
        painter.rect_filled(stage, theme::radius(14.0), Color32::from_rgb(8, 9, 12));
        let shown = match (&self.texture, &phase) {
            (Some(texture), Phase::Playing) => {
                let [w, h] = texture.size();
                let aspect = w as f32 / h.max(1) as f32;
                let fit = if stage.width() / stage.height() > aspect { vec2(stage.height() * aspect, stage.height()) } else { vec2(stage.width(), stage.width() / aspect) };
                let picture = Rect::from_center_size(stage.center(), fit);
                painter.image(texture.id(), picture, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                if state.buffering || state.seeking {
                    painter.rect_filled(picture, 0.0, Color32::from_black_alpha(110));
                    feedback::spinner(&painter, picture.center(), 18.0, 3.0, Color32::WHITE);
                }
                true
            }
            _ => false,
        };
        if !shown {
            if matches!(phase, Phase::Finding | Phase::Playing) {
                if self.still.is_none() {
                    if let Some(still) = session.still() {
                        let image = ColorImage::from_rgba_unmultiplied([still.width as usize, still.height as usize], &still.rgba);
                        self.still = Some(ui.ctx().load_texture("hand-player-still", image, TextureOptions::LINEAR));
                    }
                }
                if let Some(texture) = &self.still {
                    let [w, h] = texture.size();
                    let aspect = w as f32 / h.max(1) as f32;
                    let fit = if stage.width() / stage.height() > aspect { vec2(stage.height() * aspect, stage.height()) } else { vec2(stage.width(), stage.width() / aspect) };
                    let picture = Rect::from_center_size(stage.center(), fit);
                    painter.image(texture.id(), picture, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    painter.rect_filled(picture, 0.0, Color32::from_black_alpha(130));
                }
            }
            let centre = stage.center();
            let (line, busy) = match &phase {
                Phase::Readying { read, total } => {
                    let percent = (*read as f64 / (*total).max(1) as f64 * 100.0).round() as u32;
                    (orbiters_i18n::tr!("Getting the player ready ({percent} %)", percent = percent), true)
                }
                Phase::Finding => (tr("Finding the video…").to_string(), true),
                Phase::Playing => (tr("Opening the video…").to_string(), true),
                Phase::Failed(f) => (failure_text(f), false),
            };
            if busy {
                feedback::spinner(&painter, centre - vec2(0.0, 18.0), 16.0, 3.0, theme::fg_2());
            } else {
                widgets::icon(&painter, centre - vec2(0.0, 22.0), icons::MONITOR_PLAY, 26.0, theme::fg_3());
            }
            let mut job = Txt::new(line, 13.5).color(if busy { theme::fg_2() } else { theme::fg() }).job(stage.width() - 48.0);
            job.halign = egui::Align::Center;
            let galley = ui.painter().layout_job(job);
            let at = pos2(centre.x, centre.y + 6.0);
            let retry_y = at.y + galley.size().y + 26.;
            painter.galley(at, galley, theme::fg());
            if matches!(phase, Phase::Readying { .. }) {
                let stop = widgets::Button::new(tr("Stop")).icon(icons::X).size(widgets::Size::Sm).id_salt("hand-player-stop");
                let w = stop.desired_width(ui);
                if stop.show_at(ui, Rect::from_center_size(pos2(centre.x, retry_y), vec2(w, 32.))).clicked() {
                    super::tools::stop();
                }
            }
            if !busy {
                let retry = widgets::Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).size(widgets::Size::Sm).id_salt("hand-player-retry");
                let button = Rect::from_center_size(pos2(centre.x, retry_y), vec2(150., 32.));
                if retry.show_at(ui, button).clicked() {
                    session.retry();
                    *self = Self::default();
                    ui.ctx().request_repaint();
                }
            }
        }
        // A click on the picture plays or pauses, as on YouTube's own player.
        if phase == Phase::Playing && ui.interact(stage, Id::unique(("hand-player-stage", &session.video_id)), Sense::click()).clicked() {
            if session.paused() { session.play() } else { session.pause() }
        }

        // The controls.
        let bar = Rect::from_min_max(pos2(rect.left(), stage.bottom() + 8.0), rect.max);
        let playing = phase == Phase::Playing;
        let seekable = playing && state.seekable();
        let duration = state.duration_s.max(0.001);
        let now = ui.input(|i| i.time);

        // Timeline.
        let scrub = Rect::from_min_size(bar.min, vec2(bar.width(), 22.0));
        let track = Rect::from_center_size(scrub.center(), vec2(scrub.width(), 5.0));
        let resp = ui.interact(scrub, Id::unique(("hand-player-scrub", &session.video_id)), if seekable { Sense::click_and_drag() } else { Sense::hover() });
        if seekable {
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            if resp.is_pointer_button_down_on() || resp.dragged() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let to = ((p.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0) as f64 * duration;
                    self.dragging = Some(to);
                    if now - self.last_drag_send >= 0.2 {
                        self.last_drag_send = now;
                        session.seek(to);
                    }
                }
            } else if let Some(to) = self.dragging.take() {
                session.seek(to);
            }
        }
        let shown_pos = self.dragging.unwrap_or(state.position_s);
        let p = ui.painter();
        p.rect_filled(track, theme::radius(3.0), theme::white(if seekable { 0.12 } else { 0.06 }));
        if seekable {
            let frac = (shown_pos / duration).clamp(0.0, 1.0) as f32;
            p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * frac, track.height())), theme::radius(3.0), theme::accent());
            p.circle_filled(pos2(track.left() + track.width() * frac, track.center().y), 6.0, Color32::WHITE);
        } else if playing && state.live {
            p.rect_filled(track, theme::radius(3.0), theme::alpha(theme::DANGER, 0.55));
        }

        // Buttons.
        let size = 36.0;
        let row = bar.top() + 28.0;
        let mut x = bar.left();
        ui.add_enabled_ui(playing, |ui| {
            let (glyph, label) = if session.paused() || state.ended { (icons::PLAY, mark("Play")) } else { (icons::PAUSE, mark("Pause")) };
            if IconButton::new(glyph, label).size(size, 17.0).backdrop(theme::white(0.08)).show_at(ui, Rect::from_min_size(pos2(x, row), vec2(size, size))).clicked() {
                if session.paused() || state.ended { session.play() } else { session.pause() }
            }
            x += size + 6.0;
            ui.add_enabled_ui(seekable, |ui| {
                if IconButton::new(icons::ARROW_COUNTER_CLOCKWISE, mark("10 seconds back")).size(34.0, 16.0).show_at(ui, Rect::from_min_size(pos2(x, row + 1.0), vec2(34.0, 34.0))).clicked() {
                    session.seek((state.position_s - 10.0).max(0.0));
                }
                x += 36.0;
                if IconButton::new(icons::ARROW_CLOCKWISE, mark("10 seconds forward")).size(34.0, 16.0).show_at(ui, Rect::from_min_size(pos2(x, row + 1.0), vec2(34.0, 34.0))).clicked() {
                    session.seek((state.position_s + 10.0).min(duration));
                }
                x += 44.0;
            });
            let time = if state.live { tr("Live").to_string() } else if seekable { format!("{} / {}", clock(shown_pos), clock(duration)) } else { String::new() };
            widgets::text(ui.painter(), pos2(x, row + size * 0.5), Align2::LEFT_CENTER, &Txt::new(time, 12.5).color(if state.live { theme::DANGER } else { theme::fg_2() }).weight(weight::MEDIUM));
        });

        // Right side: volume, then close.
        let mut rx = bar.right();
        if IconButton::new(icons::X, mark("Close the player")).size(size, 17.0).show_at(ui, Rect::from_min_size(pos2(rx - size, row), vec2(size, size))).clicked() {
            outcome.closed = true;
        }
        rx -= size + 10.0;
        let vol_w = 96.0;
        let vol = Rect::from_min_size(pos2(rx - vol_w, row + (size - 20.0) * 0.5), vec2(vol_w, 20.0));
        let vresp = ui.interact(vol, Id::unique(("hand-player-volume", &session.video_id)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        if vresp.is_pointer_button_down_on() || vresp.dragged() {
            if let Some(p) = vresp.interact_pointer_pos() {
                let slider = ((p.x - vol.left()) / vol.width().max(1.0)).clamp(0.0, 1.0);
                session.set_volume(super::volume_of_slider(slider));
                if session.muted() && slider > 0.01 {
                    session.set_muted(false);
                }
            }
        }
        let vtrack = Rect::from_center_size(vol.center(), vec2(vol.width(), 4.0));
        let slider = if session.muted() { 0.0 } else { super::slider_of_volume(session.volume()) };
        let p = ui.painter();
        p.rect_filled(vtrack, theme::radius(2.0), theme::white(0.14));
        p.rect_filled(Rect::from_min_size(vtrack.min, vec2(vtrack.width() * slider, vtrack.height())), theme::radius(2.0), theme::fg_2());
        p.circle_filled(pos2(vtrack.left() + vtrack.width() * slider, vtrack.center().y), 5.0, Color32::WHITE);
        rx -= vol_w + 4.0;
        let (glyph, label) = if session.muted() || session.volume() <= 0.001 { (icons::SPEAKER_X, mark("Sound on")) } else { (icons::SPEAKER_HIGH, mark("Mute")) };
        if IconButton::new(glyph, label).size(34.0, 16.0).show_at(ui, Rect::from_min_size(pos2(rx - 34.0, row + 1.0), vec2(34.0, 34.0))).clicked() {
            let muted = !session.muted();
            session.set_muted(muted);
        }
        rx -= 34.0 + 10.0;
        if self.designs {
            outcome.design = IconButton::new(icons::PALETTE, mark("Change design")).size(34.0, 16.0).show_at(ui, Rect::from_min_size(pos2(rx - 34.0, row + 1.0), vec2(34.0, 34.0))).clicked();
            rx -= 34.0 + 10.0;
        }

        // The size this person sees (only theirs: nobody else's player changes).
        let offered = session.qualities();
        if playing && !offered.is_empty() {
            use super::quality::{self, Quality};
            let choices = quality::choices(&offered);
            let names: Vec<String> = choices.iter().map(|q| q.name()).collect();
            let items: Vec<orbiters_ui::popup::Item<'_>> = names.iter().map(|n| orbiters_ui::popup::Item::new(n)).collect();
            let chosen = session.quality();
            let value = quality::label(chosen, session.playing_lines());
            let w = 128.0;
            let at = Rect::from_min_size(pos2(rx - w, row + 3.0), vec2(w, 30.0));
            self.quality_at = Some(at);
            let picked = orbiters_ui::popup::dropdown(ui, ("hand-player-quality", &session.video_id), at, &value, &items, choices.iter().position(|q| *q == chosen), true);
            ui.interact(at, Id::unique(("hand-player-quality-tip", &session.video_id)), Sense::hover())
                .on_hover_text(tr("Video quality: changes only what you see"));
            if let Some(i) = picked {
                session.set_quality(choices.get(i).copied().unwrap_or(Quality::Auto));
            }
            if session.switching() {
                feedback::spinner(ui.painter(), pos2(at.left() - 14.0, at.center().y), 7.0, 2.0, theme::fg_2());
            }
        }

        // Keep drawing while the stream moves (the timeline) or loads (the spinner).
        if playing || matches!(phase, Phase::Finding | Phase::Readying { .. }) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_clocks() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(65.9), "1:05");
        assert_eq!(clock(3600.0 + 61.0), "1:01:01");
        assert_eq!(clock(-3.0), "0:00");
    }
}

#[test]
fn retry_download_keeps_the_viewing_and_controls() {
    use super::resolve::ResolveError;
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut view = View::default();
    // An invalid id keeps this test entirely offline, including on retry.
    let mut session = Session::empty("invalid", "", 0., 0.4, std::sync::Arc::new(|| {}), false);
    session.failure = Some(Failure::Video(ResolveError::Tools(String::new())));
    session.viewing.accepted = true;
    session.set_muted(true);
    let rect = Rect::from_min_size(pos2(0., 0.), vec2(640., 360. + CONTROLS_H));
    let pos = pos2(320., 228.);
    for events in [vec![], vec![egui::Event::PointerMoved(pos)], [true, false].map(|pressed| egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
    }).to_vec()] {
        let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            view.show(ui, rect, &mut session);
        });
        output.textures_delta.clear();
    }
    assert!(!matches!(session.failure, Some(Failure::Video(ResolveError::Tools(_)))));
    assert!(session.viewing.accepted && session.muted());
    assert_eq!(session.volume(), 0.4);
}
