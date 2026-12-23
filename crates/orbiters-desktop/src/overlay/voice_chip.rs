//! Whether N4N0 listens, where the person looks in the headset (batch 1228 N3, a user: "it's hard to tell when it's
//! listening or not"). Whatever started it (the avatar menu's Talk, N4N0's menu called up, the wake word, Social's
//! Talk), one small chip held to the headset, a little above the middle of the view, says it at a glance and without
//! reading: a ring turning around a microphone while it gets ready, N4N0's face and a microphone's level while it listens, an amber
//! microphone struck through when nothing comes from it (batch 1235), a turning ring while it thinks, a grey microphone
//! for a moment when a listen ended with nothing sent ("Not listening"), then nothing. Nothing shows while N4N0 is idle.
//!
//! Orbiters' own look (a dark rounded chip, no frame, N4N0's green), small (16 cm at 1 m: about 9°), above where
//! VRChat puts its menus and its own microphone sign, so it never covers either.

use orbiters_i18n::tr;
use std::time::{Duration, Instant};

use crate::state::Snapshot;

/// How long "Not listening" stays once a listen ended with nothing sent.
pub const ENDED_FOR: Duration = Duration::from_millis(1600);
/// And "Nothing was heard", which says more than that it ended.
pub const UNHEARD_FOR: Duration = Duration::from_millis(3000);

/// What the chip says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chip {
    /// Asked to listen, and not hearing yet.
    GettingReady,
    /// It listens and nothing at all comes from the microphone.
    Silent,
    /// The listen ended with nothing heard.
    Unheard,
    /// N4N0 listens; the microphone's level (0 to 1).
    Listening(f32),
    /// What was said is being understood, or N4N0 answers.
    Thinking,
    /// The listen ended and nothing was sent.
    Ended,
}

/// N4N0's state as the chip reads it from the service's snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub listening: bool,
    pub level: f32,
    /// Its microphone is not open yet; nothing comes from it.
    pub starting: bool,
    pub silent: bool,
    /// A sentence being transcribed, or a turn under way.
    pub thinking: bool,
}

impl Seen {
    pub fn of(snap: &Snapshot) -> Self {
        let n = &snap.n4n0;
        let on = snap.settings.n4n0.enabled && snap.settings.n4n0.assistant;
        use orbiters_n4n0::status::Hearing;
        let hearing = n.voice.hearing();
        Self {
            listening: on && n.listening,
            level: n.voice.level,
            starting: matches!(hearing, Hearing::Starting | Hearing::Opening),
            silent: n.voice.silent.is_some(),
            thinking: on && (n.voice.finalizing || n.thinking),
        }
    }
}

/// The chip's state over time: what it shows now.
#[derive(Default)]
pub struct Driver {
    /// It listened at the last look.
    was_listening: bool,
    ended_at: Option<Instant>,
}

impl Driver {
    pub fn step(&mut self, seen: Seen, now: Instant) -> Option<Chip> {
        let shown = if seen.listening && seen.starting {
            Some(Chip::GettingReady)
        } else if seen.listening && seen.silent {
            Some(Chip::Silent)
        } else if seen.listening {
            Some(Chip::Listening(seen.level.clamp(0.0, 1.0)))
        } else if seen.thinking {
            Some(Chip::Thinking)
        } else {
            None
        };
        if shown.is_some() {
            self.ended_at = None;
        } else if self.was_listening {
            // Listening went straight to idle (cancelled, or nothing said): it ends visibly. After an answer the answer
            // itself is what shows (the panel, the menus): nothing more here.
            self.ended_at = Some(now);
        }
        self.was_listening = seen.listening;
        let (chip, lasts) = if seen.silent { (Chip::Unheard, UNHEARD_FOR) } else { (Chip::Ended, ENDED_FOR) };
        shown.or_else(|| self.ended_at.filter(|at| now.duration_since(*at) < lasts).map(|_| chip))
    }
}

/// Paints the chip into `rect` (its whole picture: transparent around it).
pub fn paint(ui: &mut egui::Ui, rect: egui::Rect, chip: Chip, time: f64) {
    use egui::{pos2, vec2, Align2};
    use orbiters_ui::theme::{self, Txt};
    use orbiters_ui::widgets;
    let p = ui.painter().clone();
    let h = rect.height();
    p.rect_filled(rect, h / 2.0, theme::alpha(theme::ink_950(), 0.86));
    let face = pos2(rect.left() + h / 2.0 + 4.0, rect.center().y);
    let (word, color) = match chip {
        Chip::Listening(_) => (tr("Listening"), theme::fg()),
        Chip::Thinking => (tr("Thinking"), theme::fg()),
        Chip::Ended => (tr("Not listening"), theme::fg_3()),
        Chip::GettingReady => (tr("Getting ready"), theme::fg_2()),
        Chip::Silent => (tr("Nothing heard yet"), theme::WARN),
        Chip::Unheard => (tr("Nothing was heard"), theme::WARN),
    };
    match chip {
        Chip::Listening(level) => {
            // N4N0's face breathes with the voice it hears: it is listening, whoever looks.
            let pulse = (0.5 + 0.5 * (time * 4.0).sin() as f32) * 0.25;
            p.circle_filled(face, h * 0.30 + h * 0.10 * level.max(pulse), theme::alpha(theme::accent(), 0.28));
            crate::shared_marks::n4n0_face(&p, face, h * 0.27);
        }
        Chip::Thinking => {
            crate::shared_marks::n4n0_face(&p, face, h * 0.22);
            orbiters_ui::feedback::spinner(&p, face, h * 0.33, h * 0.05, theme::accent());
        }
        Chip::Ended => {
            widgets::icon(&p, face, orbiters_ui::icons::MICROPHONE_SLASH, h * 0.46, theme::fg_3());
        }
        Chip::GettingReady => {
            widgets::icon(&p, face, orbiters_ui::icons::MICROPHONE, h * 0.36, theme::fg_3());
            orbiters_ui::feedback::spinner(&p, face, h * 0.33, h * 0.05, theme::fg_3());
        }
        Chip::Silent | Chip::Unheard => {
            widgets::icon(&p, face, orbiters_ui::icons::MICROPHONE_SLASH, h * 0.46, theme::WARN);
        }
    }
    let x = face.x + h * 0.48;
    widgets::text_truncated(&p, pos2(x, rect.center().y), Align2::LEFT_CENTER, &Txt::new(word, h * 0.36).color(color), rect.right() - x - h * 0.3);
    if let Chip::Listening(level) = chip {
        // The microphone's level as three bars at the right end: they move when the person speaks.
        let base = pos2(rect.right() - h * 0.62, rect.center().y);
        for (i, k) in [0.55f32, 1.0, 0.7].into_iter().enumerate() {
            let tall = h * (0.12 + 0.34 * (level * k).min(1.0));
            let at = base + vec2(i as f32 * h * 0.14, 0.0);
            p.rect_filled(egui::Rect::from_center_size(at, vec2(h * 0.075, tall)), h * 0.04, theme::accent());
        }
    }
}

/// In SteamVR: the chip's overlay, made the first time N4N0 listens and kept until the overlay ends.
pub use host::VoiceChip;

mod host {
    use super::*;
    use crate::overlay::{Canvas, Presenter, KEY};
    use orbiters_openvr::{self as vr, overlay_flag, Matrix34};

    /// The chip's pixels and size in the play space: 16 cm wide at 1 m, 13° above the middle of the view.
    const PX: [u32; 2] = [440, 96];
    const WIDTH_M: f32 = 0.16;
    const AT: f32 = 1.0;
    const UP: f32 = 0.23;
    /// Above the panels around VRChat's menus (they go to 30), under the quit card.
    const ORDER: u32 = 900;
    /// Painted again this often while it moves (the level, the ring).
    const FRAME: Duration = Duration::from_millis(66);

    fn placed() -> Matrix34 {
        Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, UP], [0.0, 0.0, 1.0, -AT]] }
    }

    struct Made {
        handle: vr::OverlayHandle,
        canvas: Canvas,
        presented: crate::overlay::presented::Presented,
        painted: Option<(Instant, Chip)>,
        shown: bool,
    }

    #[derive(Default)]
    pub struct VoiceChip {
        driver: Driver,
        made: Option<Made>,
        /// SteamVR would not make it: not tried again (the menus still say it).
        refused: bool,
    }

    impl VoiceChip {
        fn make(overlay: &vr::Overlay) -> Result<Made, i32> {
            let handle = crate::overlay::slots::create(overlay, &format!("{KEY}.voice-chip"), "N4N0 listening")?; // i18n: not shown (a name for SteamVR)
            let _ = overlay.set_width_in_meters(handle, WIDTH_M);
            let _ = overlay.set_sort_order(handle, ORDER);
            let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
            let _ = overlay.set_transform_device_relative(handle, 0, &placed());
            Ok(Made { handle, canvas: Canvas::new(PX[0], PX[1]), presented: Default::default(), painted: None, shown: false })
        }

        /// One turn of the overlay's loop.
        pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, snap: &Snapshot, time: f64) {
            let chip = self.driver.step(Seen::of(snap), Instant::now());
            let Some(chip) = chip else {
                if let Some(made) = self.made.as_mut().filter(|m| m.shown) {
                    made.shown = false;
                    let _ = overlay.hide(made.handle);
                }
                return;
            };
            if self.made.is_none() && !self.refused {
                match Self::make(overlay) {
                    Ok(made) => self.made = Some(made),
                    Err(code) => {
                        self.refused = true;
                        crate::overlay::vr_log::line(&format!("voice chip: SteamVR would not make its overlay ({code})")); // i18n: not shown (a log's line)
                    }
                }
            }
            let Some(made) = self.made.as_mut() else { return };
            let moving = !matches!(chip, Chip::Ended | Chip::Silent | Chip::Unheard);
            let stale = made.painted.is_none_or(|(at, was)| was != chip || (moving && at.elapsed() >= FRAME));
            if stale {
                made.painted = Some((Instant::now(), chip));
                let size = egui::vec2(PX[0] as f32, PX[1] as f32);
                made.canvas.paint_ui(time, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size).shrink(4.0), chip, time));
                let damage = made.canvas.damage();
                made.presented.hand_over(damage, Instant::now(), |r| presenter.show_part(overlay, made.handle, made.canvas.pixels(), PX[0], PX[1], r));
            }
            if !made.shown {
                made.shown = true;
                let _ = overlay.show(made.handle);
            }
        }

        /// The overlay ends: taken down (SteamVR would on this process's end too).
        pub fn destroy(&mut self, overlay: &vr::Overlay) {
            if let Some(made) = self.made.take() {
                let _ = overlay.destroy(made.handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(listening: bool, thinking: bool) -> Seen {
        Seen { listening, level: 0.4, thinking, ..Seen::default() }
    }

    /// Batch 1228 N3: listening, thinking and not listening are told apart at a glance, and the end of a listen shows.
    #[test]
    fn says_listening_thinking_and_the_end_of_a_listen() {
        let mut d = Driver::default();
        let t = Instant::now();
        assert_eq!(d.step(seen(false, false), t), None, "idle: nothing in the view");
        assert_eq!(d.step(seen(true, false), t), Some(Chip::Listening(0.4)));
        // A sentence sent: thinking, then the answer shows elsewhere and the chip goes.
        assert_eq!(d.step(seen(false, true), t), Some(Chip::Thinking));
        assert_eq!(d.step(seen(false, false), t), None, "after an answer nothing more here");
        // A listen cancelled or that heard nothing: "Not listening", for a moment.
        assert_eq!(d.step(seen(true, false), t), Some(Chip::Listening(0.4)));
        assert_eq!(d.step(seen(false, false), t + Duration::from_millis(10)), Some(Chip::Ended));
        assert_eq!(d.step(seen(false, false), t + ENDED_FOR - Duration::from_millis(1)), Some(Chip::Ended));
        assert_eq!(d.step(seen(false, false), t + ENDED_FOR + Duration::from_millis(20)), None);
        // Listening again cuts the end short.
        assert_eq!(d.step(seen(true, false), t), Some(Chip::Listening(0.4)));
    }

    /// Batch 1235: it never says "Listening" before the microphone is open, nor while nothing comes from it, and says at the end
    /// that nothing was heard, longer.
    #[test]
    fn says_getting_ready_and_that_nothing_is_heard() {
        let mut d = Driver::default();
        let t = Instant::now();
        assert_eq!(d.step(Seen { starting: true, ..seen(true, false) }, t), Some(Chip::GettingReady));
        assert_eq!(d.step(seen(true, false), t), Some(Chip::Listening(0.4)));
        assert_eq!(d.step(Seen { silent: true, ..seen(true, false) }, t), Some(Chip::Silent));
        assert_eq!(d.step(Seen { silent: true, ..seen(false, false) }, t), Some(Chip::Unheard));
        assert_eq!(d.step(Seen { silent: true, ..seen(false, false) }, t + ENDED_FOR + Duration::from_millis(100)), Some(Chip::Unheard));
        assert_eq!(d.step(Seen { silent: true, ..seen(false, false) }, t + UNHEARD_FOR + Duration::from_millis(1)), None);
    }

    /// The chip over a made-up world, at its own pixels, for a person to check:
    /// `ORBITERS_VOICE_SHOTS=<folder> cargo test -p orbiters-desktop --bin orbiters-desktop paints_the_chip -- --ignored`.
    #[test]
    #[ignore]
    fn paints_the_chip() {
        use egui::{pos2, vec2, Color32, Rect};
        let dir = std::env::var("ORBITERS_VOICE_SHOTS").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("orbiters-voice-shots"));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (960u32, 400u32);
        for (tag, language) in [("en", orbiters_i18n::Language::En), ("fr", orbiters_i18n::Language::Fr)] {
            orbiters_i18n::set_language_here(language);
            for (name, chip) in [("ready", Chip::GettingReady), ("listening", Chip::Listening(0.7)), ("silent", Chip::Silent), ("unheard", Chip::Unheard), ("thinking", Chip::Thinking), ("ended", Chip::Ended)] {
                let mut canvas = crate::overlay::Canvas::new(w, h);
                for k in 0..10 {
                    canvas.paint_ui(k as f64 * 0.1, |ui| {
                        let p = ui.painter();
                        p.rect_filled(Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, h as f32 * 0.6)), 0.0, Color32::from_rgb(92, 130, 190));
                        p.rect_filled(Rect::from_min_size(pos2(0.0, h as f32 * 0.6), vec2(w as f32, h as f32 * 0.4)), 0.0, Color32::from_rgb(70, 96, 60));
                        p.rect_filled(Rect::from_min_size(pos2(640.0, 120.0), vec2(120.0, 200.0)), 8.0, Color32::from_rgb(240, 200, 120));
                        paint(ui, Rect::from_min_size(pos2(260.0, 60.0), vec2(440.0, 96.0)).shrink(4.0), chip, k as f64 * 0.1);
                    });
                }
                let path = dir.join(format!("chip-{name}-{tag}.png"));
                crate::overlay::menu_pages::write_png(&path, w, h, canvas.pixels()).unwrap();
                println!("{}", path.display());
            }
        }
    }

    #[test]
    fn paints_each_state_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::set_language_here(language);
            for chip in [Chip::GettingReady, Chip::Listening(0.6), Chip::Silent, Chip::Unheard, Chip::Thinking, Chip::Ended] {
                let mut canvas = crate::overlay::Canvas::new(440, 96);
                let pixels = canvas.paint_ui(0.5, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(440.0, 96.0)).shrink(4.0), chip, 0.5));
                assert!(pixels.chunks(4).any(|px| px[3] > 0), "{language:?} {chip:?}: something painted");
            }
        }
    }
}
