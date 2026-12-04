//! Translation's sheet, from All tools: live translation of the text seen in VR, turned on or off, who translates, into
//! which language, and what it is doing now in one plain line. Laid out as the sheet of settings is (a row's name and
//! what it is about down the left, its choices on the right), so it reads as one family with it.

use super::*;
use orbiters_core::settings::TranslateProvider;
use orbiters_i18n::{tr, tr_ctx};

const ROW_ON: usize = 0;
const ROW_WHO: usize = 1;
const ROW_INTO: usize = 2;
const ROW_ENGLISH: usize = 3;
const ROW_STATUS: usize = 4;
const ROW_MEMORY: usize = 5;
/// Orbiters' notice and its I agree, under the rows.
const ROW_NOTICE: usize = 6;
/// The On button's width: it says how starting goes on it (batch 1203), Off the rest.
const ON_W: f32 = 522.0;

fn row(i: usize) -> f32 {
    8.0 + i as f32 * 76.0
}
const X: f32 = 276.0;
const HIGH: f32 = 58.0;

/// What can be pressed on this sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TranslatePick {
    On(bool),
    Provider(TranslateProvider),
    /// The next language, or the one before.
    Into(bool),
    KeepEnglish(bool),
    /// Accepts that, with Orbiters translating, the text seen in VR is sent to Orbiters.
    Agree,
}

pub use crate::translate_words::*;

pub(super) fn translate_items(facts: &Facts) -> Vec<Item> {
    let f = &facts.translate;
    let mut out = Vec::new();
    // On says how starting goes, on the button itself (batch 1203); Off beside it.
    let y = row(ROW_ON) + 4.0;
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::On(true))), rect: r(X, y, ON_W, HIGH), look: Look::TranslateOn });
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::On(false))), rect: r(X + ON_W + 12.0, y, 1000.0 - X - ON_W - 12.0, HIGH), look: Look::Choice { icon: icons::PROHIBIT, label: tr_ctx("switch", "Off"), on: !f.enabled } });
    let mut choices = |i: usize, list: Vec<(TranslatePick, &'static str, &'static str, bool)>| {
        let w = (1000.0 - X - 12.0 * (list.len() as f32 - 1.0)) / list.len() as f32;
        for (n, (pick, icon, label, on)) in list.into_iter().enumerate() {
            out.push(Item { action: Action::Set(Pick::Translate(pick)), rect: r(X + n as f32 * (w + 12.0), row(i) + 4.0, w, HIGH), look: Look::Choice { icon, label, on } });
        }
    };
    choices(
        ROW_WHO,
        vec![
            (TranslatePick::Provider(TranslateProvider::ThisComputer), icons::CPU, tr("This computer"), f.provider == TranslateProvider::ThisComputer),
            (TranslatePick::Provider(TranslateProvider::Address), icons::BROADCAST, tr("AI server"), f.provider == TranslateProvider::Address),
            (TranslatePick::Provider(TranslateProvider::Orbiters), icons::N4N0_MARK, tr("Orbiters"), f.provider == TranslateProvider::Orbiters),
        ],
    );
    choices(ROW_ENGLISH, vec![(TranslatePick::KeepEnglish(true), icons::CHECK, tr("Leave English"), f.keep_english), (TranslatePick::KeepEnglish(false), icons::TEXT_T, tr("Translate it too"), !f.keep_english)]);
    let y = row(ROW_INTO) + 4.0;
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Into(false))), rect: r(X, y + 1.0, 56.0, 56.0), look: Look::Step(false) });
    out.push(Item { action: Action::Idle, rect: r(X + 64.0, y, 1000.0 - X - 128.0, HIGH), look: Look::TranslateTarget });
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Into(true))), rect: r(1000.0 - 56.0, y + 1.0, 56.0, 56.0), look: Look::Step(true) });
    if f.provider == TranslateProvider::Orbiters && !f.agreed {
        out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Agree)), rect: r(1000.0 - 220.0, row(ROW_NOTICE), 220.0, HIGH), look: Look::Choice { icon: icons::CHECK, label: tr("I agree"), on: false } });
    }
    out
}

pub(super) fn draw_translate(p: &Painter, facts: &Facts) {
    let rows = [
        (ROW_ON, tr("Translation"), tr("Text you see, in your language, where it is")),
        (ROW_WHO, tr("Translator"), tr("Who translates what is read")),
        (ROW_INTO, tr("Into"), tr("The language you read")),
        (ROW_ENGLISH, tr("English"), tr("VRChat's menus and most names")),
        (ROW_STATUS, tr("Now"), tr("What it is doing")),
        (ROW_MEMORY, tr("Memory"), tr("What translation holds on this computer")),
    ];
    for (i, name, about) in rows {
        let y = row(i);
        p.text(pos2(26.0, y + 15.0), Align2::LEFT_CENTER, name, look::font(20.0, weight::BOLD), look::label());
        let mut job = egui::text::LayoutJob::simple(about.to_string(), look::font(15.0, weight::MEDIUM), look::label(), X - 40.0);
        job.wrap.max_rows = 2;
        p.galley(pos2(26.0, y + 28.0), p.layout_job(job), look::label());
    }
    let f = &facts.translate;
    let y = row(ROW_STATUS);
    let mut job = egui::text::LayoutJob::simple(status_words(f), look::font(19.0, weight::SEMIBOLD), look::label(), 1000.0 - X);
    job.wrap.max_rows = 2;
    p.galley(pos2(X, y + 6.0), p.layout_job(job), look::label());
    if let Some(advice) = small_model_advice(f) {
        let mut job = egui::text::LayoutJob::simple(advice, look::font(16.0, weight::MEDIUM), look::muted(), 1000.0 - X);
        job.wrap.max_rows = 2;
        p.galley(pos2(X, y + 66.0), p.layout_job(job), look::muted());
    }
    let mut job = egui::text::LayoutJob::simple(memory_line(f), look::font(17.0, weight::MEDIUM), look::label(), 1000.0 - X);
    job.wrap.max_rows = 2;
    p.galley(pos2(X, row(ROW_MEMORY) + 6.0), p.layout_job(job), look::label());
    if f.provider == TranslateProvider::Orbiters && !f.agreed {
        let mut job = egui::text::LayoutJob::simple(orbiters_notice_on(facts.desktop).to_string(), look::font(16.0, weight::MEDIUM), look::muted(), 1000.0 - X - 240.0);
        job.wrap.max_rows = 3;
        p.galley(pos2(X, row(ROW_NOTICE) + 2.0), p.layout_job(job), look::muted());
    }
}

/// The On button: lit while on (or on its way), the stage it is at in bold and what it usually takes, or what it found, below.
pub(super) fn draw_on(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let b = on_button(&facts.translate);
    let radius = look::radius(14.0);
    let (fill, ink, icon) = match b.tone {
        OnTone::Off => (if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE }, look::label(), icons::GLOBE),
        OnTone::Busy => (look::ACCENT_SOFT, look::label(), icons::HOURGLASS_MEDIUM),
        OnTone::On => (look::accent(), look::on_accent(), icons::GLOBE),
        OnTone::Problem => (theme::mix(theme::WARN, look::TILE, 0.72), look::label(), icons::WARNING_CIRCLE),
    };
    p.rect_filled(rect, radius, fill);
    if b.tone == OnTone::Problem {
        p.rect_stroke(rect, radius, Stroke::new(2.0, theme::WARN), egui::StrokeKind::Inside);
    }
    let title_font = look::font(19.0, weight::SEMIBOLD);
    let Some(detail) = &b.detail else {
        let wide = p.layout_no_wrap(b.title.clone(), title_font.clone(), ink).size().x;
        let left = rect.center().x - (wide + 34.0) / 2.0;
        widgets::icon(p, pos2(left + 12.0, rect.center().y), icon, 24.0, ink);
        p.text(pos2(left + 34.0, rect.center().y), Align2::LEFT_CENTER, &b.title, title_font, ink);
        return;
    };
    let tint = if b.tone == OnTone::Problem { theme::WARN } else { ink };
    widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icon, 24.0, tint);
    let text_w = rect.width() - 56.0;
    p.text(pos2(rect.left() + 48.0, rect.top() + 19.0), Align2::LEFT_CENTER, fit(p, &b.title, &title_font, text_w), title_font, ink);
    // The detail steps down to 12 px before it is cut: what a stage usually takes is the point of it.
    let small = [14.0, 13.0, 12.0]
        .into_iter()
        .map(|size| look::font(size, weight::MEDIUM))
        .find(|font| p.layout_no_wrap(detail.clone(), font.clone(), ink).size().x <= text_w)
        .unwrap_or_else(|| look::font(12.0, weight::MEDIUM));
    p.text(pos2(rect.left() + 48.0, rect.top() + 41.0), Align2::LEFT_CENTER, fit(p, detail, &small, text_w), small, ink.gamma_multiply(0.82));
}

pub(super) fn draw_target(p: &Painter, rect: Rect, facts: &Facts) {
    draw_stepper_name(p, rect, icons::GLOBE, target_name(&facts.translate.target));
}

pub(super) fn translate_caption(action: Action, desktop: bool) -> Option<(String, String)> {
    let (a, b) = match action {
        Action::Translate => (tr("Translation"), tr("Signs and chat in your language, laid over the text where it is.")),
        Action::Set(Pick::Translate(TranslatePick::Provider(TranslateProvider::ThisComputer))) => (tr("This computer"), tr("An AI app here (LM Studio, Ollama): nothing leaves your computer.")),
        Action::Set(Pick::Translate(TranslatePick::Provider(TranslateProvider::Address))) => (tr("AI server"), tr("An AI server on your network, at the address set in Orbiters' Settings.")),
        Action::Set(Pick::Translate(TranslatePick::Provider(TranslateProvider::Orbiters))) => (tr("Orbiters"), orbiters_notice_on(desktop)),
        Action::Set(Pick::Translate(TranslatePick::Into(_))) => (tr("Into"), tr("The language translations are written in.")),
        _ => return None,
    };
    Some((a.to_string(), b.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ModelHeld, ProcessUsage, TranslateState, TranslateStatus};

    #[test]
    fn the_language_steps_round() {
        assert_eq!(target_after("en", true), "fr");
        assert_eq!(target_after("en", false), "it");
        assert_eq!(target_after("pt-br", true), "de", "tags match whatever their case");
        assert_eq!(target_after("xx", true), "fr", "an unknown language starts from English");
    }

    #[test]
    fn the_sheet_offers_each_choice_and_asks_before_orbiters() {
        let mut facts = Facts { sheet: Some(Sheet::Translate), ..Facts::default() };
        facts.translate = TranslateFacts { enabled: true, provider: TranslateProvider::Orbiters, target: "fr".into(), keep_english: true, agreed: false, status: TranslateStatus::default(), usage: Vec::new() };
        let items = translate_items(&facts);
        let picks: Vec<_> = items.iter().filter_map(|i| if let Action::Set(Pick::Translate(p)) = i.action { Some(p) } else { None }).collect();
        for p in [TranslatePick::On(true), TranslatePick::On(false), TranslatePick::Provider(TranslateProvider::ThisComputer), TranslatePick::Provider(TranslateProvider::Orbiters), TranslatePick::Into(true), TranslatePick::Agree] {
            assert!(picks.contains(&p), "{p:?}");
        }
        facts.translate.agreed = true;
        assert!(!translate_items(&facts).iter().any(|i| i.action == Action::Set(Pick::Translate(TranslatePick::Agree))), "asked once");
        // Nothing overlaps.
        let items = translate_items(&facts);
        for (i, a) in items.iter().enumerate() {
            for b in &items[i + 1..] {
                assert!(!a.rect.intersects(b.rect) || a.rect.intersect(b.rect).area() < 1.0, "{:?} {:?}", a.action, b.action);
            }
        }
    }

    #[test]
    fn the_status_says_what_it_waits_for() {
        let mut f = TranslateFacts { enabled: true, ..Default::default() };
        f.status.state = TranslateState::Downloading { done: 50, total: 200 };
        assert!(status_words(&f).contains("25"));
        f.status.state = TranslateState::NoLocalTranslator;
        assert!(status_words(&f).contains("LM Studio"));
        f.enabled = false;
        assert!(status_words(&f).starts_with("Off"));
    }

    /// Batch 1203: the On button says each stage of starting as it happens, with what it usually takes, then that it is on
    /// and what it found (or that nothing was found yet), and every way it can stop with what to do.
    #[test]
    fn the_on_button_says_each_stage_and_what_stops_it() {
        let mut f = TranslateFacts { enabled: false, ..Default::default() };
        let b = on_button(&f);
        assert_eq!((b.title.as_str(), b.detail.is_none(), b.tone), ("On", true, OnTone::Off), "off: a plain On");
        f.enabled = true;
        let stage = |f: &TranslateFacts| {
            let b = on_button(f);
            (b.title, b.detail.unwrap_or_default(), b.tone)
        };
        let cases: Vec<(TranslateState, &str, &str, OnTone)> = vec![
            (TranslateState::Off, "Starting…", "about 1 s", OnTone::Busy),
            (TranslateState::Starting, "Starting…", "text reader", OnTone::Busy),
            (TranslateState::Downloading { done: 10, total: 40 }, "text reader · 25 %", "Once only", OnTone::Busy),
            (TranslateState::DownloadingTranslator { done: 316, total: 632 }, "translator · 50 %", "632 MB", OnTone::Busy),
            (TranslateState::LoadingTranslator, "Loading the translator…", "usually 4 s", OnTone::Busy),
            (TranslateState::Looking, "Reading the screen…", "first look", OnTone::Busy),
            (TranslateState::Waking, "Waking the translator…", "AI app", OnTone::Busy),
            (TranslateState::NoLocalTranslator, "No translator on this computer", "LM Studio", OnTone::Problem),
            (TranslateState::NoMemory { free_mb: 900, needs_mb: 1500 }, "Not enough memory", "900 MB free, the translator needs 1.5 GB", OnTone::Problem),
            (TranslateState::NoVrchat, "VRChat not found", "Start VRChat", OnTone::Problem),
            (TranslateState::NeedsAgreement, "Waiting for you", "Agree below", OnTone::Problem),
            (TranslateState::NeedsAddress, "No AI server address", "Settings", OnTone::Problem),
            (TranslateState::Problem { key: "The built-in translator could not be downloaded.".into(), detail: None }, "Download failed", "Check the connection", OnTone::Problem),
            (TranslateState::Problem { key: "The text reader could not be downloaded.".into(), detail: None }, "Download failed", "Off and On", OnTone::Problem),
            (TranslateState::Problem { key: "SteamVR does not show the headset's view.".into(), detail: None }, "No view to read", "restart SteamVR", OnTone::Problem),
            (TranslateState::Problem { key: "VRChat's window cannot be read here.".into(), detail: None }, "No window to read", "captured", OnTone::Problem),
            (TranslateState::Problem { key: "The AI server does not answer.".into(), detail: None }, "Stopped by a problem", "does not answer", OnTone::Problem),
        ];
        for (state, title, detail, tone) in cases {
            f.status.state = state.clone();
            let (t, d, k) = stage(&f);
            assert!(t.contains(title) && d.contains(detail) && k == tone, "{state:?}: {t:?} / {d:?} / {k:?}");
        }
        // A stage that takes long says for how long.
        f.status.state = TranslateState::LoadingTranslator;
        f.status.state_s = 5;
        assert_eq!(stage(&f).0, "Loading the translator… 5 s");
        f.status.state_s = 0;
        // Once a look was read: on, and what it found, or that nothing was found yet.
        f.status.state = TranslateState::Looking;
        f.status.looks = 4;
        assert_eq!(stage(&f), ("On: no text found yet".into(), "Look at a sign or the chat: text in view is translated.".into(), OnTone::On));
        f.status.lines = 2;
        f.status.first_line = Some("Bienvenue au club".into());
        f.status.state = TranslateState::Translating(2);
        assert_eq!(stage(&f), ("On: translating".into(), "Found “Bienvenue au club”: its translation is on its way".into(), OnTone::On));
        f.status.shown = 1;
        assert_eq!(stage(&f).1, "First found: “Bienvenue au club”");
        f.status.state = TranslateState::Paused;
        assert_eq!(stage(&f).0, "On: paused");
    }

    /// Batch 1203: the model's memory line reads the process that holds it from the footprint's rows (a fake sampler here):
    /// what it holds beyond its memory before On, with its shares while it works; loading; back to "0 MB · stopped" once
    /// let go; and no memory of ours when something else translates.
    #[test]
    fn the_memory_line_follows_the_model_to_nothing() {
        use crate::state::TranslateModel;
        let sampled = |mb: f32| vec![ProcessUsage { name: "SteamVR overlay".into(), role: "overlay".into(), memory_mb: mb, cpu_percent: 0.0, part: true, gpu_percent: Some(2.0), ..Default::default() }];
        let model = |held| Some(TranslateModel { role: "overlay".into(), before_mb: Some(210.0), held });
        let mut f = TranslateFacts { enabled: true, provider: TranslateProvider::ThisComputer, ..Default::default() };
        assert_eq!(memory_line(&f), "Translation model: 0 MB · stopped", "never loaded");
        f.status.model = model(ModelHeld::Loading);
        assert_eq!(memory_line(&f), "Translation model: loading into memory", "nothing measured yet");
        f.usage = sampled(700.0);
        assert_eq!(memory_line(&f), "Translation model: loading, 490 MB in memory so far");
        f.status.model = model(ModelHeld::InMemory);
        f.usage = sampled(1172.0);
        let line = memory_line(&f);
        assert!(line.starts_with("Translation model: 962 MB in memory · CPU 0 % · GPU 2 %"), "{line}");
        assert!(line.contains("SteamVR overlay"), "says which process holds it: {line}");
        f.usage = sampled(2238.0);
        assert!(memory_line(&f).starts_with("Translation model: 2.0 GB in memory"), "a batch's scratch counts while it works");
        // Off: the model let go, the process's row going back down second by second.
        f.enabled = false;
        f.status.model = model(ModelHeld::Released);
        f.usage = sampled(600.0);
        assert_eq!(memory_line(&f), "Translation model: stopped, 390 MB still going back to the system");
        f.usage = sampled(228.0);
        assert_eq!(memory_line(&f), "Translation model: 0 MB · stopped", "within the reading runtime's 18 MB: nothing");
        f.status.model = None;
        assert_eq!(memory_line(&f), "Translation model: 0 MB · stopped");
        // Someone else translates: no memory of ours to show.
        f.enabled = true;
        f.provider = TranslateProvider::Orbiters;
        assert!(memory_line(&f).contains("Orbiters' server"));
        f.provider = TranslateProvider::ThisComputer;
        f.status.server = Some("http://127.0.0.1:1234/v1".into());
        assert!(memory_line(&f).contains("AI app"));
    }

    /// The On button and the memory line fit their places in every language.
    #[test]
    fn the_on_button_s_sheet_has_room_for_the_memory_row() {
        let facts = Facts { sheet: Some(Sheet::Translate), ..Facts::default() };
        let items = translate_items(&facts);
        let on = items.iter().find(|i| i.look == Look::TranslateOn).expect("an On button");
        assert!(on.rect.width() >= 400.0, "wide enough for a stage and what it takes");
        assert!(row(ROW_MEMORY) + HIGH <= row(ROW_NOTICE), "the memory row before the notice");
    }
}
