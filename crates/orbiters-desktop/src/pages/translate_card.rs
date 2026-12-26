//! Live translation in VR (of VRChat's window, on a Mac) on the Settings page: the same choices and the same status line as the orbit menu's
//! Translation sheet, plus what needs a keyboard there (an AI server's address, the model to ask).

use super::settings_registry::{CARD_TRANSLATION, TRANSLATION_READS};
use super::{section, Cx};
use crate::translate_words::{memory_line, on_button, orbiters_notice_both, orbiters_notice_on, small_model_advice, status_words, target_name, world_words, OnButton, OnTone, TranslateFacts, TARGETS};
use egui::{vec2, Sense, Ui};
use orbiters_core::here::HERE;
use orbiters_core::settings::{Settings, TranslateProvider, TranslateShow};
use orbiters_i18n::tr;
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size};
use orbiters_ui::icons;

fn wrapped(ui: &mut Ui, text: &str, size: f32, color: egui::Color32, strong: bool) {
    let mut txt = Txt::new(text, size).color(color).line_height(size * 1.35);
    if strong {
        txt = txt.weight(weight::SEMIBOLD);
    }
    let galley = ui.painter().layout_job(txt.job(ui.available_width()));
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
}

/// Where starting is, beside the switch (batch 1203, the On button of the menus): the stage in bold and what it usually takes,
/// or that it is on and what it found, or what stopped it and what to do.
fn stage(ui: &mut Ui, b: &OnButton) {
    // The switch after it, at the control's right edge.
    let width = (ui.available_width() - 56.0).max(120.0);
    // (one line where the words were measured to fit; a Mac's own are longer)
    let detail = b.detail.as_ref().map(|detail| {
        let mut job = Txt::new(detail, 11.5).color(theme::fg_2()).job(width - 26.0);
        job.wrap.max_rows = if HERE.eye_picture { 1 } else { 2 };
        ui.painter().layout_job(job)
    });
    let height = detail.as_ref().map_or(36.0, |d| (19.0 + d.size().y).max(36.0));
    let (rect, _) = ui.allocate_exact_size(vec2(width, if b.tone == OnTone::Off { 36.0 } else { height }), Sense::hover());
    let p = ui.painter();
    let (icon, tint) = match b.tone {
        OnTone::Off => return,
        OnTone::Busy => (icons::HOURGLASS_MEDIUM, theme::fg()),
        OnTone::On => (icons::CHECK_CIRCLE, theme::accent()),
        OnTone::Problem => (icons::WARNING_CIRCLE, theme::WARN),
    };
    widgets::icon(p, egui::pos2(rect.left() + 10.0, rect.center().y), icon, 18.0, tint);
    let w = rect.width() - 26.0;
    let title = Txt::new(&b.title, 13.0).weight(weight::SEMIBOLD).color(if b.tone == OnTone::Problem { theme::WARN } else { theme::fg() });
    let mut job = title.job(w);
    job.wrap.max_rows = 1;
    p.galley(egui::pos2(rect.left() + 26.0, rect.top()), p.layout_job(job), theme::fg());
    if let Some(detail) = detail {
        p.galley(egui::pos2(rect.left() + 26.0, rect.top() + 19.0), detail, theme::fg_2());
    }
}

/// The card is on the screen: the service measures the processes every second for the memory line (at most every second).
fn watch(ui: &Ui, cx: &Cx) {
    if !crate::win_cover::is_shown(ui.ctx()) {
        return;
    }
    let id = egui::Id::new("translate-watch-asked");
    let now = ui.ctx().input(|i| i.time);
    let last = ui.ctx().data(|d| d.get_temp::<f64>(id));
    if last.is_none_or(|t| now - t >= 1.0 || now < t) {
        ui.ctx().data_mut(|d| d.insert_temp(id, now));
        cx.ctl.watch_translation();
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
}

/// The card. Whether the settings changed.
pub fn card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings) -> bool {
    let mut changed = false;
    let snap = cx.snap;
    section(ui, cx, index, icons::GLOBE, tr(CARD_TRANSLATION), Some(tr("Signs and chat in your language, laid over the text where it is.")), |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        let t = &mut draft.translate;
        let facts_of = |t: &orbiters_core::settings::TranslateSettings| TranslateFacts {
            enabled: t.on_here(),
            provider: t.provider,
            target: t.target.clone().unwrap_or_else(|| orbiters_i18n::language().plain().tag().to_string()),
            keep_english: t.keep_english,
            agreed: if HERE.eye_picture { t.orbiters_agreed } else { t.orbiters_agreed_window },
            show: t.show,
            camera: t.camera,
            status: (*snap.translate).clone(),
            usage: (*snap.n4n0.resources).clone(),
        };
        let button = on_button(&facts_of(t));
        widgets::field(ui, tr("Translation"), Some(tr(TRANSLATION_READS)), 420.0, |ui| {
            ui.horizontal(|ui| {
                stage(ui, &button);
                let mut on = t.on_here();
                if widgets::toggle(ui, "translate-on", &mut on) {
                    t.turn(on);
                    changed = true;
                }
            });
        });
        // What macOS must allow first, as beside the menus' own settings (a Mac's; nothing elsewhere).
        if let (_, Some(needs @ crate::state::OrbitNeeds::ScreenRecording)) = super::settings::orbit_now(snap) {
            if t.on_here() {
                wrapped(ui, tr("macOS does not let Orbiters - N4N0 see VRChat's window, so nothing in it can be read. Allow it, switch Orbiters - N4N0 on in System Settings if macOS opens it, then quit and reopen Orbiters - N4N0."), 13.0, theme::WARN, false);
                if Button::new(tr("Allow screen recording")).size(Size::Sm).id_salt("translate-allow").show(ui).clicked() {
                    cx.ctl.orbit_allow(needs);
                }
            }
        }
        widgets::field(ui, tr("Into"), Some(tr("The language translations are written in.")), 260.0, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(260.0, 30.0), Sense::hover());
            let app = orbiters_i18n::language().plain().tag().to_string();
            let app_name = format!("{} ({})", target_name(&app), tr("the app's language"));
            let mut names: Vec<String> = vec![app_name];
            names.extend(TARGETS.iter().map(|(_, n)| n.to_string()));
            let items: Vec<Item> = names.iter().map(|n| Item::new(n)).collect();
            let at = match &t.target {
                None => Some(0),
                Some(tag) => TARGETS.iter().position(|(x, _)| x.eq_ignore_ascii_case(tag)).map(|i| i + 1),
            };
            let shown = at.map_or_else(|| names[0].clone(), |i| names[i].clone());
            if let Some(picked) = popup::dropdown(ui, "translate-into", rect, &shown, &items, at, true) {
                let new = if picked == 0 { None } else { Some(TARGETS[picked - 1].0.to_string()) };
                if new != t.target {
                    t.target = new;
                    changed = true;
                }
            }
        });
        widgets::field(ui, tr("Translator"), Some(tr("Who translates what is read.")), 330.0, |ui| {
            let options = [
                SegOption::new(TranslateProvider::ThisComputer, tr("This computer")),
                SegOption::new(TranslateProvider::Address, tr("AI server")),
                SegOption::new(TranslateProvider::Orbiters, tr("Orbiters")),
            ];
            changed |= widgets::segmented(ui, "translate-provider", &mut t.provider, &options, true);
        });
        match t.provider {
            TranslateProvider::ThisComputer => wrapped(ui, tr("An AI app on this computer: LM Studio, Ollama or llama.cpp's server, with a model loaded. Nothing leaves your computer."), 13.0, theme::fg_2(), false),
            TranslateProvider::Address => {
                widgets::field(ui, tr("Address"), Some(tr("An OpenAI-compatible server on your network, such as LM Studio's.")), 260.0, |ui| {
                    let r = widgets::text_field(ui, "translate-server", &mut t.server, "http://192.168.1.20:1234", 260.0, true);
                    if r.lost_focus() {
                        changed = true;
                    }
                });
            }
            TranslateProvider::Orbiters => {
                // Here one agreement covers both places the text is read (verify-r15 B7): VR, and VRChat's window on the desktop, each asked for until then.
                let agreed = t.agreed_here();
                wrapped(ui, if HERE.eye_picture { orbiters_notice_both() } else { orbiters_notice_on(true) }, 13.0, if agreed { theme::fg_2() } else { theme::fg() }, !agreed);
                if !agreed && Button::new(tr("I agree")).size(Size::Sm).id_salt("translate-agree").show(ui).clicked() {
                    t.orbiters_agreed |= HERE.eye_picture;
                    t.orbiters_agreed_window = true;
                    changed = true;
                }
            }
        }
        // The model, once a server answered with its list.
        let status = &snap.translate;
        if t.provider != TranslateProvider::Orbiters && !status.models.is_empty() {
            widgets::field(ui, tr("Model"), Some(tr("Of those the AI server offers. Automatic picks one made for translating when there is one.")), 260.0, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(260.0, 30.0), Sense::hover());
                let mut names = vec![tr("Automatic").to_string()];
                names.extend(status.models.iter().cloned());
                let items: Vec<Item> = names.iter().map(|n| Item::new(n)).collect();
                let at = if t.model.is_empty() { Some(0) } else { status.models.iter().position(|m| *m == t.model).map(|i| i + 1) };
                let shown = at.map_or_else(|| t.model.clone(), |i| names[i].clone());
                if let Some(picked) = popup::dropdown(ui, "translate-model", rect, &shown, &items, at, true) {
                    t.model = if picked == 0 { String::new() } else { status.models[picked - 1].clone() };
                    changed = true;
                }
            });
        }
        widgets::field(ui, tr("English"), Some(tr("VRChat's menus and most names are in English.")), 48.0, |ui| {
            changed |= widgets::toggle(ui, "translate-english", &mut t.keep_english);
        });
        if HERE.vr_overlay {
            widgets::field(ui, tr("Where translations show"), Some(tr("Over all text in view, or only what a frame in your hand aims at")), 330.0, |ui| {
                let options = [SegOption::new(TranslateShow::World, tr("In the world")), SegOption::new(TranslateShow::Hand, tr("Held screen"))];
                changed |= widgets::segmented(ui, "translate-show", &mut t.show, &options, true);
            });
        }
        widgets::field(ui, tr("By VRChat's camera"), Some(tr("A Translate tile beside VRChat's camera: what its picture shows is translated on it.")), 48.0, |ui| {
            changed |= widgets::toggle(ui, "translate-camera", &mut t.camera);
        });
        // Where the mouse's movement over VRChat's window can be heard (Windows).
        if cfg!(windows) && HERE.window_text {
            widgets::field(ui, tr("Follow mouse turns"), Some(tr("In VRChat on the desktop, translations also follow your mouse turns between reads. Experimental: early in a session, they can hide more often while you turn.")), 48.0, |ui| {
                changed |= widgets::toggle(ui, "translate-mouse", &mut t.follow_mouse);
            });
        }
        widgets::separator(ui);
        let facts = facts_of(t);
        wrapped(ui, &status_words(&facts), 14.0, theme::fg(), true);
        // The model's memory, measured every second while the card shows (batch 1203).
        let top = ui.cursor().min;
        wrapped(ui, &memory_line(&facts), 13.0, theme::fg(), false);
        if ui.is_rect_visible(egui::Rect::from_min_size(top, vec2(ui.available_width(), 20.0))) {
            watch(ui, cx);
        }
        if let Some(advice) = small_model_advice(&facts) {
            wrapped(ui, &advice, 13.0, theme::fg_2(), false);
        }
        if let Some(world) = world_words(&facts) {
            wrapped(ui, world, 13.0, theme::fg_2(), false);
        }
        // Two minutes of how translations follow the world, recorded from the headset (batch 1130 M round 11): a file in the logs
        // folder asks the overlay, which records while it translates and removes it at the end.
        if t.on_here() {
            let flag = orbiters_core::paths::logs_dir().join(crate::translate_words::RECORD_FLAG);
            match status.recording_s {
                Some(left) => wrapped(ui, &orbiters_i18n::tr!("Recording how translations follow the world: {seconds} s left. Walk, turn and jump as usual.", seconds = left), 12.0, theme::fg(), false),
                None if flag.is_file() => wrapped(ui, if HERE.eye_picture { tr("The recording starts as soon as Translation runs in your headset.") } else { tr("The recording starts as soon as translations show over VRChat.") }, 12.0, theme::fg_3(), false),
                None => {
                    if Button::new(tr("Record two minutes")).size(Size::Sm).id_salt("translate-record").show(ui).clicked() {
                        let _ = std::fs::write(&flag, b"");
                    }
                }
            }
        }
        if let crate::state::TranslateState::Problem { detail: Some(detail), .. } = &status.state {
            wrapped(ui, detail, 12.0, theme::fg_3(), false);
        }
        if t.on_here() && status.look_ms.is_some() {
            let ms = status.look_ms.unwrap_or(0);
            wrapped(ui, &orbiters_i18n::tr!("A look costs {ms} ms of one processor core.", ms = ms), 12.0, theme::fg_3(), false);
        }
        wrapped(ui, if HERE.eye_picture { tr("In VR: All tools, Translation.") } else { tr("In VRChat: All tools, Translation.") }, 12.0, theme::fg_3(), false);
    });
    changed
}
