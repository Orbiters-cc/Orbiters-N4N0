//! Translation's sheet, from All tools: live translation of the text seen in VR, turned on or off, who translates, into
//! which language, and what it is doing now in one plain line. Laid out as the sheet of settings is (a row's name and
//! what it is about down the left, its choices on the right), so it reads as one family with it.

use super::*;
use orbiters_core::settings::{TranslateProvider, TranslateShow};
use orbiters_i18n::{tr, tr_ctx};

const ROW_ON: usize = 0;
const ROW_WHO: usize = 1;
const ROW_INTO: usize = 2;
const ROW_ENGLISH: usize = 3;
/// In a headset only: in the world, or through a frame held in the hand (batch 1130 M round 10). The desktop reads VRChat's window.
const ROW_WHERE: usize = 4;
/// The On button's width: it says how starting goes on it (batch 1203), Off the rest.
const ON_W: f32 = 522.0;

/// What it is doing: under the last row of choices.
fn row_status(desktop: bool) -> usize {
    if desktop {
        ROW_WHERE
    } else {
        ROW_WHERE + 1
    }
}

/// The translation model's memory (batch 1203), under the status.
fn row_memory(desktop: bool) -> usize {
    row_status(desktop) + 1
}

/// Orbiters' notice and its I agree, under the rows. In a headset, where the Where row is, it takes the memory row's place
/// while it is asked (no model of ours is in memory then), so that the sheet keeps its height.
fn row_notice(desktop: bool) -> usize {
    if desktop {
        row_memory(true) + 1
    } else {
        row_memory(false)
    }
}

/// Orbiters asked about and not agreed to yet: its notice is up.
fn asking(f: &TranslateFacts) -> bool {
    f.provider == TranslateProvider::Orbiters && !f.agreed
}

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
    /// Where translations show in a headset.
    Show(TranslateShow),
    /// The Translate tile by VRChat's camera: on or off.
    Camera(bool),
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
    if !facts.desktop {
        choices(
            ROW_WHERE,
            vec![
                (TranslatePick::Show(TranslateShow::World), icons::GLOBE, tr("In the world"), f.show == TranslateShow::World),
                (TranslatePick::Show(TranslateShow::Hand), icons::DEVICE_MOBILE, tr("Held screen"), f.show == TranslateShow::Hand),
            ],
        );
    }
    let y = row(ROW_INTO) + 4.0;
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Into(false))), rect: r(X, y + 1.0, 56.0, 56.0), look: Look::Step(false) });
    out.push(Item { action: Action::Idle, rect: r(X + 64.0, y, 1000.0 - X - 128.0, HIGH), look: Look::TranslateTarget });
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Into(true))), rect: r(1000.0 - 56.0, y + 1.0, 56.0, 56.0), look: Look::Step(true) });
    if f.provider == TranslateProvider::Orbiters && !f.agreed {
        out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Agree)), rect: r(1000.0 - 220.0, row(row_notice(facts.desktop)), 220.0, HIGH), look: Look::Choice { icon: icons::CHECK, label: tr("I agree"), on: false } });
    }
    out
}

pub(super) fn draw_translate(p: &Painter, facts: &Facts) {
    let mut rows = vec![
        (ROW_ON, tr("Translation"), tr("Text you see, in your language, where it is")),
        (ROW_WHO, tr("Translator"), tr("Who translates what is read")),
        (ROW_INTO, tr("Into"), tr("The language you read")),
        (ROW_ENGLISH, tr("English"), tr("VRChat's menus and most names")),
    ];
    if !facts.desktop {
        rows.push((ROW_WHERE, tr("Where translations show"), tr("Over all text in view, or only what a frame in your hand aims at")));
    }
    rows.push((row_status(facts.desktop), tr("Now"), tr("What it is doing")));
    let f = &facts.translate;
    // The memory row, unless Orbiters' notice has its place (in a headset, while Orbiters is asked about).
    let memory_shown = row_notice(facts.desktop) != row_memory(facts.desktop) || !asking(f);
    if memory_shown {
        rows.push((row_memory(facts.desktop), tr("Memory"), tr("What translation holds on this computer")));
    }
    for (i, name, about) in rows {
        let y = row(i);
        p.text(pos2(26.0, y + 15.0), Align2::LEFT_CENTER, name, look::font(20.0, weight::BOLD), look::label());
        let mut job = egui::text::LayoutJob::simple(about.to_string(), look::font(15.0, weight::MEDIUM), look::label(), X - 40.0);
        job.wrap.max_rows = 2;
        p.galley(pos2(26.0, y + 28.0), p.layout_job(job), look::label());
    }
    let y = row(row_status(facts.desktop));
    let mut job = egui::text::LayoutJob::simple(status_words(f), look::font(19.0, weight::SEMIBOLD), look::label(), 1000.0 - X);
    job.wrap.max_rows = 2;
    let status = p.layout_job(job);
    let under_status = y + 6.0 + status.size().y + 4.0;
    p.galley(pos2(X, y + 6.0), status, look::label());
    if let Some(advice) = small_model_advice(f) {
        // Under the status, whole, above the memory row (batch 1130 M: at the status's +66 its two lines ran into the memory
        // line): the largest size from 16 down to 13 at which it fits there.
        // The row under the status is the memory's, or in VR the notice's while Orbiters asks.
        let room = row(row_status(facts.desktop) + 1) + 2.0 - under_status;
        let galley = [16.0, 15.0, 14.0, 13.0]
            .into_iter()
            .map(|size| p.layout_job(egui::text::LayoutJob::simple(advice.clone(), look::font(size, weight::MEDIUM), look::muted(), 1000.0 - X)))
            .find(|g| g.size().y <= room)
            .unwrap_or_else(|| {
                let mut job = egui::text::LayoutJob::simple(advice.clone(), look::font(13.0, weight::MEDIUM), look::muted(), 1000.0 - X);
                job.wrap.max_rows = 2;
                p.layout_job(job)
            });
        p.galley(pos2(X, under_status), galley, look::muted());
    }
    if memory_shown {
        let at = row(row_memory(facts.desktop));
        let mut job = egui::text::LayoutJob::simple(memory_line(f), look::font(17.0, weight::MEDIUM), look::label(), 1000.0 - X);
        job.wrap.max_rows = 2;
        let memory = p.layout_job(job);
        let under_memory = at + 6.0 + memory.size().y + 6.0;
        p.galley(pos2(X, at + 6.0), memory, look::label());
        // Under the memory line: which way translations follow the world (round 11), so a drift has its reason in sight. Not
        // with Orbiters' notice, which has that place.
        if let Some(world) = world_words(f).filter(|_| !asking(f)) {
            let mut job = egui::text::LayoutJob::simple(world.to_string(), look::font(15.0, weight::MEDIUM), look::muted(), 1000.0 - X);
            job.wrap.max_rows = 2;
            p.galley(pos2(X, under_memory), p.layout_job(job), look::muted());
        }
    }
    if asking(f) {
        let mut job = egui::text::LayoutJob::simple(orbiters_notice_on(facts.desktop).to_string(), look::font(16.0, weight::MEDIUM), look::muted(), 1000.0 - X - 240.0);
        job.wrap.max_rows = 3;
        p.galley(pos2(X, row(row_notice(facts.desktop)) + 2.0), p.layout_job(job), look::muted());
    }
}

/// The On button: lit while on (or on its way), the stage it is at in bold and what it usually takes, or what it found, below.
pub(super) fn draw_on(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let b = on_button(&facts.translate);
    let radius = look::radius(14.0);
    let (fill, ink, icon) = match b.tone {
        OnTone::Off => (if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() }, look::label(), icons::GLOBE),
        OnTone::Busy => (look::accent_soft(), look::label(), icons::HOURGLASS_MEDIUM),
        OnTone::On => (look::accent(), look::on_accent(), icons::GLOBE),
        OnTone::Problem => (theme::mix(theme::WARN, look::tile(), 0.72), look::label(), icons::WARNING_CIRCLE),
    };
    p.tile_filled(rect, radius, fill);
    if b.tone == OnTone::Problem {
        p.tile_stroke(rect, radius, Stroke::new(2.0, theme::WARN), egui::StrokeKind::Inside);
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
        Action::Set(Pick::Translate(TranslatePick::Camera(true))) => (tr("Translate"), tr("What VRChat's camera shows is translated on its picture. Hold it still on the text.")),
        Action::Set(Pick::Translate(TranslatePick::Camera(false))) => (tr("Stop translating"), tr("The camera goes back to being only a camera.")),
        Action::Set(Pick::Translate(TranslatePick::Show(TranslateShow::World))) => (tr("In the world"), tr("Every text in view is read, its translation laid over it where it is.")),
        Action::Set(Pick::Translate(TranslatePick::Show(TranslateShow::Hand))) => {
            (tr("Held screen"), tr("A screen in front of you: aim it at a sign and hold it still, and its picture shows the translations over the text. Point at it and hold grip to move it."))
        }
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
        facts.translate = TranslateFacts { enabled: true, provider: TranslateProvider::Orbiters, target: "fr".into(), keep_english: true, agreed: false, status: TranslateStatus::default(), ..Default::default() };
        let items = translate_items(&facts);
        let picks: Vec<_> = items.iter().filter_map(|i| if let Action::Set(Pick::Translate(p)) = i.action { Some(p) } else { None }).collect();
        for p in [
            TranslatePick::On(true),
            TranslatePick::On(false),
            TranslatePick::Provider(TranslateProvider::ThisComputer),
            TranslatePick::Provider(TranslateProvider::Orbiters),
            TranslatePick::Into(true),
            TranslatePick::Show(TranslateShow::World),
            TranslatePick::Show(TranslateShow::Hand),
            TranslatePick::Agree,
        ] {
            assert!(picks.contains(&p), "{p:?}");
        }
        // Everything on the page, the agreement's button under the status included.
        assert!(items.iter().all(|i| i.rect.bottom() <= 576.0), "{:?}", items.iter().map(|i| i.rect.bottom()).fold(0.0, f32::max));
        // On the desktop VRChat's window is read: no frame to hold.
        let desk = Facts { desktop: true, ..facts.clone() };
        assert!(!translate_items(&desk).iter().any(|i| matches!(i.action, Action::Set(Pick::Translate(TranslatePick::Show(_))))));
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
        f.status.world = crate::state::WorldFollow::NoAnchor;
        assert!(world_words(&f).is_some_and(|w| w.contains("no N4N0 anchor")));
        f.status.world = crate::state::WorldFollow::Eyes;
        assert!(world_words(&f).is_some_and(|w| w.contains("eyes anchor")));
        f.status.state = TranslateState::Aim { camera: false };
        assert!(status_words(&f).contains("screen"));
        f.enabled = false;
        assert!(status_words(&f).starts_with("Off"));
        assert_eq!(world_words(&f), None, "nothing to follow while off");
        // Off, but by VRChat's camera: what it does there.
        f.camera = true;
        f.status.state = TranslateState::Aim { camera: true };
        assert!(status_words(&f).contains("camera"), "{}", status_words(&f));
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
            (TranslateState::Problem { key: "VRChat's window cannot be read here.".into(), detail: None }, "No window to read", if cfg!(target_os = "macos") { "macOS gives no picture" } else { "captured" }, OnTone::Problem),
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
        // Round 10: through a pane, on and waiting for it to be held still on text.
        f.status.state = TranslateState::Aim { camera: false };
        assert_eq!((stage(&f).0, stage(&f).2), ("On: on the held screen".into(), OnTone::On));
        f.status.state = TranslateState::Aim { camera: true };
        assert!(stage(&f).1.contains("VRChat's camera"));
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
        assert!(row(row_memory(true)) + HIGH <= row(row_notice(true)), "the memory row before the notice");
        // In a headset the Where row comes first, and the notice takes the memory row's place: the sheet keeps its height.
        assert_eq!(row_notice(false), row_memory(false));
        assert!(row(row_notice(false)) + HIGH <= 576.0 && row(row_notice(true)) + HIGH <= 576.0);
    }
}
