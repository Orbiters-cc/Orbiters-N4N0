//! Settings in a page of the window, frame by frame, with made-up state (REQUEST21 2): every row it draws is in the
//! registry and every entry of the registry is drawn, the search lists and opens a setting, links land on theirs, the
//! settings moved from the N4N0 page save the same values as there, and each view has one scrolling region.

use super::*;
use crate::backend::{Backend, Ctl};
use crate::ipc::N4n0Command;
use crate::pages::settings_registry::{self as registry, Group, Open, ENTRIES};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Vec2};
use orbiters_i18n::{in_language, Language};
use orbiters_ui::toast::Toasts;
use std::sync::{Arc, Mutex};

/// What Settings asked of the app: the settings changed (as patches) and N4N0's commands.
#[derive(Default)]
struct Recorder {
    patches: Mutex<Vec<serde_json::Value>>,
    n4n0: Mutex<Vec<N4n0Command>>,
    /// The worker's log as the service keeps it.
    worker: Mutex<Option<Vec<String>>>,
    bridge: Mutex<Vec<crate::addon::shown::Command>>,
    /// Orbiters sign-ins asked for (each opens the browser in the app).
    sign_ins: Mutex<u32>,
    /// What the linked accounts' card asked (b1203).
    links: Mutex<Vec<crate::parts::vrchat_link::Ask>>,
    /// Update actions triggered from Settings (b1220).
    updates: Mutex<Vec<crate::ipc::UpdateAction>>,
    /// What the other VRChat tools' card asked (batch 1235).
    other_tools: Mutex<Vec<crate::parts::other_tools::Ask>>,
    db_import: Mutex<Vec<crate::parts::db_import::Ask>>,
    /// What the VRChat sign-in asked (batch 1260).
    vrchat: Mutex<Vec<crate::controller::vrchat_login::Command>>,
}

impl Backend for Recorder {
    fn bridge_command(&self, command: crate::addon::shown::Command) {
        self.bridge.lock().unwrap().push(command);
    }
    fn vrchat_login(&self, command: crate::controller::vrchat_login::Command) {
        self.vrchat.lock().unwrap().push(command);
    }
    fn n4n0(&self, command: N4n0Command) {
        self.n4n0.lock().unwrap().push(command);
    }
    fn patch_settings(&self, patch: serde_json::Value) {
        self.patches.lock().unwrap().push(patch);
    }
    fn view(&self) -> Arc<Snapshot> {
        Arc::new(Snapshot::new(Settings::default()))
    }
    fn take_notices(&self) -> Vec<crate::controller::Notice> {
        Vec::new()
    }
    fn library_version(&self) -> u64 {
        0
    }
    fn attach(&self, _ctx: &egui::Context) {}
    fn start_capture(&self) {}
    fn stop_capture(&self) {}
    fn pause_capture(&self, _paused: bool) {}
    fn start_test_capture(&self) {}
    fn import_raw_capture(&self, _dir: PathBuf) {}
    fn trash_session(&self, _dir: PathBuf) {}
    fn clean_up(&self, _trim: Vec<PathBuf>, _delete: Vec<PathBuf>) {}
    fn reconstruct(&self, _dir: PathBuf) {}
    fn stop_reconstruction(&self) {}
    fn unqueue_reconstruction(&self, _dir: PathBuf) {}
    fn send_to_mixer(&self, _dir: PathBuf, _title: String) {}
    fn db_import(&self, ask: crate::parts::db_import::Ask) {
        self.db_import.lock().unwrap().push(ask);
    }
    fn other_tools(&self, ask: crate::parts::other_tools::Ask) {
        self.other_tools.lock().unwrap().push(ask);
    }
    fn sign_in(&self) {
        *self.sign_ins.lock().unwrap() += 1;
    }
    fn vrchat_link(&self, ask: crate::parts::vrchat_link::Ask) {
        self.links.lock().unwrap().push(ask);
    }
    fn reopen_sign_in(&self) {}
    fn cancel_sign_in(&self) {}
    fn sign_out(&self) {}
    fn request_worker_log(&self) {}
    fn worker_log(&self) -> Option<Vec<String>> {
        self.worker.lock().unwrap().clone()
    }
    fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<PathBuf>) {}
    fn upload_preview(&self, _world_id: String, _world_name: String, _session: PathBuf) {}
    fn request_maps(&self) {}
    fn maps(&self) -> Option<crate::state::MapsMine> {
        None
    }
    fn frames(&self, _chunk: crate::state::FrameChunk) {}
    fn headset(&self, _in_use: bool) {}
    fn walk_boost(&self, _strength: f32) {}
    fn osc_reconnect(&self) {}
    fn updates(&self, action: crate::ipc::UpdateAction) {
        self.updates.lock().unwrap().push(action);
    }
    fn quit(&self) {}
}

/// Settings alone in a window of `size`, its state and what it asked.
struct Harness {
    ctx: egui::Context,
    recorder: Arc<Recorder>,
    ctl: Ctl,
    snap: Snapshot,
    toasts: Toasts,
    state: State,
    time: f64,
    size: Vec2,
    go: Option<super::super::Go>,
    notice: Option<fn(&mut egui::Ui, Rect)>,
}

fn notice(ui: &mut egui::Ui, page: Rect, s: Snapshot) {
    let ctl: Ctl = Arc::new(Recorder::default());
    let _ = crate::pages::consent::Consent::default().show(ui, page, &s, &ctl, false);
}

/// The first run's cards, while they are open: the wheel over the page is the page's, and so are the words typed in its search.
#[test]
fn the_notices_leave_settings_its_wheel_and_its_search() {
    // (The first card, and the one about private captures.)
    for world in [false, true] {
        let mut harness = Harness::new();
        harness.notice = Some(if world {
            |ui, page| {
                let mut s = Snapshot::new(Settings::default());
                (s.settings.usage, s.settings.diagnostics, s.private_captures) = (orbiters_core::settings::UsageSettings::answer(true), orbiters_core::settings::DiagnosticsSettings::answer(true), true);
                notice(ui, page, s);
            }
        } else {
            |ui, page| notice(ui, page, Snapshot::new(Settings::default()))
        });
        harness.open("n4n0");
        // (A row of the page's middle, the only one of its name: over the card at its foot the wheel is the card's.)
        let seen: Vec<(String, Rect)> = harness.state.seen.iter().map(|(_, label, r)| (label.to_string(), *r)).collect();
        let (label, row) = seen.iter().find(|(l, r)| (200.0..450.0).contains(&r.center().y) && seen.iter().filter(|(other, _)| other == l).count() == 1).cloned().expect("a row in view");
        let before = row.center();
        harness.frame(vec![Event::PointerMoved(before)]);
        harness.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }]);
        harness.settle();
        let scrolled = harness.row(&label).center().y < before.y - 80.0;
        harness.press(pos2(1000.0, 70.0));
        harness.frame(vec![Event::Text("fps".into())]);
        assert_eq!((scrolled, harness.state.query.as_str()), (true, "fps"), "world {world}: the wheel, and the search");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn video_settings_before_and_with_the_home_game() {
    let mut harness = Harness::new();
    // The videos folder and the frame rate are chosen before a game runs; a recording itself waits for Home's game.
    assert!(open_of(&harness.snap, None).video_recording, "the settings are there with no game");
    assert!(!harness.snap.video_recording(), "nothing to record yet");
    harness.snap.launcher.camera = true;
    harness.snap.launcher.desktop_game = Some(std::process::id());
    assert!(open_of(&harness.snap, None).video_recording);
    assert!(harness.snap.video_recording());
    let mut draft = harness.snap.settings.clone();
    draft.video.dir = crate::pages::cache_root().join("recordings");
    let cx = Cx { ctl: &harness.ctl, snap: &harness.snap, toasts: &mut harness.toasts, entered: 0., visit: 1, windowed: true, gpu: None, top: 0., go: None };
    let mut canvas = crate::overlay::Canvas::zoomed(840, 720, 1.);
    let rgba = canvas.paint_ui(2., |ui| {
        orbiters_ui::anim::set_live(ui.ctx(), false);
        video_card(ui, &cx, 0, &ui.ctx().clone(), &mut draft, &mut harness.state);
    });
    assert!(rgba.chunks_exact(4).any(|pixel| pixel[3] > 200));
    let cache = crate::pages::cache_root();
    std::fs::create_dir_all(&cache).unwrap();
    image::save_buffer(cache.join("video-settings.png"), rgba, 840, 720, image::ColorType::Rgba8).unwrap();
}

impl Harness {
    /// Signed in, with every card's switches on that show more rows: the most Settings can draw here.
    fn new() -> Self {
        crate::audio_devices::made_up_mics();
        crate::audio_devices::stand_in(Vec::new(), Vec::new());
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let recorder = Arc::new(Recorder::default());
        let ctl: Ctl = recorder.clone();
        let mut s = Settings::default();
        s.n4n0.afk_message_enabled = true;
        s.n4n0.calls = true;
        s.n4n0.player_room_light = true;
        s.floating.watch = true;
        s.walk_boost.enabled = true;
        s.orbit.camera_tiles = true;
        s.orbit.closing = orbiters_core::settings::ClosingEffect::Fire;
        s.performance.record_mic = true;
        s.launch.performance = true;
        s.translate.provider = orbiters_core::settings::TranslateProvider::Address;
        // A gun changed the avatar once: Who can change my avatar shows.
        s.avatar_gun.changed_once = true;
        // A background: its colors and its motion show.
        s.appearance.background = orbiters_core::appearance::Background::AeroShards;
        let mut snap = Snapshot::new(s);
        // An AI server that offers models (the translator's Model row).
        snap.translate.set(crate::state::TranslateStatus { models: vec!["made-up-model".into()], ..Default::default() });
        snap.account.state = AccountState::SignedIn { username: "TestMember".into() };
        snap.vrchat_login.allowed = true;
        // An owner of Orbiters, who has New Year's Day before its date.
        snap.new_year_trial = true;
        snap.settings.new_year.trial = true;
        snap.bridge.allowed = true;
        snap.bridge.part = installed();
        snap.n4n0.player = true;
        snap.n4n0.player_light = true;
        snap.n4n0.player_designs = true;
        // Calls open to this account (they start as "coming soon", their switch greyed).
        snap.n4n0.calls.link = crate::state::CallLink::Off;
        // The add-on listening: its address, token, controls and recent actions show.
        snap.bridge.listening = true;
        // The other VRChat tools here, each with a copy of its database.
        {
            use crate::parts::other_tools::{Row, Standing, Status, Tool};
            snap.other_tools = Status { called: String::new(), rows: [Tool::Vrcx, Tool::Vrcx0, Tool::Vrcx0Nanashi, Tool::Vrcnext].map(|tool| Row { tool, standing: Standing::UpToDate, last: Some((1, 2)), first: Some(1), newest: None, copies: 2, restored: None }).to_vec() };
        }
        Self { ctx, recorder, ctl, snap, toasts: Toasts::default(), state: State::default(), time: 0.0, size: vec2(1280.0, 820.0), go: None, notice: None }
    }

    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), events, ..Default::default() };
        let Self { ctx, ctl, snap, toasts, state, go, .. } = self;
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl, snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
            show(ui, &mut cx, state);
            if let Some(notice) = self.notice {
                notice(ui, ui.max_rect());
            }
            *go = cx.go;
        });
        // Nothing paints these frames.
        output.textures_delta.clear();
        output
    }

    /// Frames enough for every card to have entered and settled.
    fn settle(&mut self) -> egui::FullOutput {
        let mut out = self.frame(Vec::new());
        for _ in 0..40 {
            out = self.frame(Vec::new());
        }
        out
    }

    fn open(&mut self, target: &str) -> egui::FullOutput {
        assert!(self.state.open(target, self.time), "{target} opens");
        self.settle()
    }

    fn press(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
    }

    /// Where the row labelled `label` of the sub-tab shown was drawn.
    fn row(&self, label: &str) -> Rect {
        self.state.seen.iter().find(|(_, l, _)| l == label).map(|(_, _, r)| *r).unwrap_or_else(|| panic!("no row {label:?} in {:?}", self.state.seen.iter().map(|s| &s.1).collect::<Vec<_>>()))
    }

    fn patches(&self) -> Vec<serde_json::Value> {
        self.recorder.patches.lock().unwrap().clone()
    }
}

/// The gates the harness opens: no window GPU to choose here.
const HERE: Open = Open { mac_vr: [false; 7], video_recording: orbiters_core::here::HERE.video_recording, bridge: true, bridge_absent: false, vrchat_login: true, gpu_choice: false, gpu_split: false, avatar_gun: true, devices: true, other_tools: [true; 4], tool_backup: true, new_year: [true; 2] };

impl Harness {
    /// Every switch and choice that hides another off, signed out of nothing else: the other conditional state.
    fn dependencies_off(&mut self) {
        let s = &mut self.snap.settings;
        s.n4n0.afk_message_enabled = false;
        s.n4n0.calls = false;
        s.n4n0.player_room_light = false;
        s.floating.watch = false;
        s.floating.screen.button = false;
        (s.orbit.wheel, s.orbit.quick_menu) = (false, false);
        s.walk_boost.enabled = false;
        s.orbit.camera_tiles = false;
        s.orbit.closing = orbiters_core::settings::ClosingEffect::None;
        s.performance.record_mic = false;
        s.launch.performance = false;
        s.translate.provider = orbiters_core::settings::TranslateProvider::ThisComputer;
        s.appearance.background = orbiters_core::appearance::Background::None;
        s.new_year.trial = false;
        self.snap.account.state = AccountState::SignedOut;
        self.snap.translate.set(crate::state::TranslateStatus::default());
    }

    /// Every row and every control the sub-tab shown drew that no setting claims, and is neither a status row nor an action.
    fn unclaimed(&self, group: Group) -> Vec<String> {
        let mut out = Vec::new();
        for (card, _) in &self.state.seen_cards {
            if !ENTRIES.iter().any(|e| e.group == group && e.card == *card) {
                out.push(format!("the card {card:?} has no entry"));
            }
        }
        for (card, label, _) in &self.state.seen {
            let known = ENTRIES.iter().any(|e| e.group == group && e.card == *card && e.has_row(label)) || registry::is_status_row(card, label);
            if !known {
                out.push(format!("{card} › row {label:?}"));
            }
        }
        for (card, key, _) in &self.state.seen_controls {
            if registry::claim(group, card, key) == registry::Claim::Nobody {
                out.push(format!("{card} › control {key:?}"));
            }
        }
        // A key drawn more often than settings name it is another control under a name already taken (chips and tiles are
        // the several choices of one setting).
        let mut counted = std::collections::BTreeMap::<(&str, &str), usize>::new();
        for ((card, key, _), kind) in self.state.seen_controls.iter().zip(&self.state.seen_kinds) {
            if !matches!(*kind, "chip" | "tile") && matches!(registry::claim(group, card, key), registry::Claim::Setting(_)) {
                *counted.entry((card, key)).or_default() += 1;
            }
        }
        for ((card, key), drawn) in counted {
            let named = ENTRIES.iter().filter(|e| e.group == group && e.card == card && e.controls.contains(&key)).count();
            if drawn > named {
                out.push(format!("{card} › control {key:?} is drawn {drawn} times, named by {named}"));
            }
        }
        out
    }
}

/// The test the registry is held to, in both states of every dependency: each row Settings draws is a setting's or a
/// status row, and each control (toggle, slider, segments, step slider, text field, dropdown, button, chip, tile) is a
/// setting's (in its row, or named by it) or a listed action. A control nobody claims is a setting nobody can search.
#[test]
fn every_row_and_control_drawn_in_settings_belongs_to_a_setting() {
    for off in [false, true] {
        let mut h = Harness::new();
        if off {
            h.dependencies_off();
        }
        for group in registry::groups(&HERE) {
            h.open(group.id());
            assert_eq!(h.state.group(), group);
            assert!(!h.state.seen_controls.is_empty(), "{group:?} draws no control");
            let unclaimed = h.unclaimed(group);
            assert!(unclaimed.is_empty(), "dependencies {}: {group:?}: drawn without a registry entry (pages/settings_registry.rs):\n{}", if off { "off" } else { "on" }, unclaimed.join("\n"));
        }
    }
}

/// And the other way, in both states (every dependency on, every dependency off): every setting that can show here is
/// drawn where the registry says (a row of it, a control of it, or its whole card) exactly when what it needs is so; when
/// it is not, the setting it needs is drawn and a search result leads there. No setting is skipped. (Each dependency's
/// other states, mixed ones included, are in `every_dependency_in_each_of_its_states`.)
#[test]
fn every_setting_of_the_registry_is_drawn_where_it_says() {
    let drawn = |h: &Harness, e: &registry::Entry| {
        let card = h.state.seen_cards.iter().find(|(c, r)| *c == e.card && r.height() > 1.0).map(|(_, r)| *r);
        let row = h.state.seen.iter().any(|(c, label, _)| *c == e.card && e.has_row(label));
        let control = h.state.seen_controls.iter().any(|(c, k, _)| *c == e.card && e.controls.contains(&k.as_str()));
        card.is_some() && (row || control || e.whole)
    };
    let mut wrong = Vec::new();
    for off in [false, true] {
        let mut h = Harness::new();
        if off {
            h.dependencies_off();
        }
        let state = if off { "off" } else { "on" };
        // The gates as the page itself opens them in this state (signed out, there is no VRChat account card).
        let open = super::open_of(&h.snap, None);
        for group in registry::groups(&open) {
            h.open(group.id());
            for e in registry::of_group(group, &open) {
                match super::hidden_by(e, &h.snap) {
                    None => {
                        if !drawn(&h, e) {
                            wrong.push(format!("dependencies {state}: {} shows here, and is not drawn in {group:?} › {}", e.id, e.card));
                        }
                    }
                    Some((needs, when)) => {
                        if drawn(&h, e) {
                            wrong.push(format!("dependencies {state}: {} is drawn while {when:?}", e.id));
                        }
                        let mut parent = registry::entry(needs.parent).expect("its parent is an entry");
                        // (One that is hidden itself is shown by its own parent: the first of the chain that shows.)
                        while let Some((above, _)) = super::hidden_by(parent, &h.snap) {
                            parent = registry::entry(above.parent).expect("its parent is an entry");
                        }
                        if parent.group != e.group || !drawn(&h, parent) {
                            wrong.push(format!("dependencies {state}: {} is hidden, and {} that shows it is not drawn beside it", e.id, parent.id));
                        }
                        if target_of(e, &h.snap).id != parent.id {
                            wrong.push(format!("dependencies {state}: a result for {} does not lead to {}", e.id, parent.id));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Major 10's case: Direct calls searched with Calls off. The result says what it needs; Enter opens Calls' sub-tab and
/// lights the Calls switch (not the card); the banner names Direct calls and why it is not there.
#[test]
fn a_hidden_setting_says_what_it_needs_and_lights_its_switch() {
    let mut h = Harness::new();
    h.snap.settings.n4n0.calls = false;
    h.open("account");
    h.state.stage_search("direct calls");
    let texts = super::super::rest::texts(&h.settle());
    assert!(texts.contains("Shown when Calls is on"), "{texts}");
    let id = h.state.search_id.expect("the search field");
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frame(Vec::new());
    assert_eq!(registry::search("direct calls", &HERE)[0].entry.id, "n4n0.direct-calls");
    h.key(egui::Key::Enter);
    let texts = super::super::rest::texts(&h.settle_a_little_more());
    assert_eq!(h.state.group(), Group::N4n0);
    assert_eq!(h.state.found, Some("n4n0.direct-calls"));
    let jump = h.state.jump.expect("something is lit");
    assert_eq!(jump.id, "n4n0.calls", "the switch that shows it is lit, not its card");
    assert!(jump.lit.is_some(), "and it was found and brought into view");
    assert!(texts.contains("Shown when Calls is on"), "the banner says why: {texts}");
    // A link to it does the same.
    let mut h = Harness::new();
    h.snap.settings.n4n0.calls = false;
    h.open("n4n0.direct-calls");
    assert_eq!(h.state.jump.map(|j| j.id), Some("n4n0.calls"));
    // With Calls on, Direct calls itself.
    let mut h = Harness::new();
    h.open("n4n0.direct-calls");
    assert_eq!(h.state.jump.map(|j| j.id), Some("n4n0.direct-calls"));
}

/// Who can change my avatar is not in Settings, nor found by its search, until a gun first changed the avatar (Enzo,
/// 2026-11-24: the surprise is the default, its first notice says it can be turned off); from then on it is, its
/// segments drawn, and it comes in with its entrance while the page is open.
#[test]
fn the_avatar_gun_setting_shows_once_a_gun_changed_the_avatar() {
    if !orbiters_core::here::HERE.vrchat_runs {
        return;
    }
    let mut h = Harness::new();
    let mut s = (*h.snap.settings).clone();
    s.avatar_gun.changed_once = false;
    h.snap.settings = s.clone().into();
    h.open("n4n0");
    let gun = |h: &Harness| h.state.seen_controls.iter().any(|(card, key, _)| *card == super::super::avatar_gun::TITLE && key == "avatar-gun-allow");
    assert!(!gun(&h), "not drawn before the first change");
    assert!(registry::search("who can change my avatar", &super::open_of(&h.snap, None)).iter().all(|f| f.entry.id != "n4n0.avatar-gun"), "not found either");
    // The first change, Settings open: it comes in.
    s.avatar_gun.changed_once = true;
    h.snap.settings = s.into();
    h.settle();
    assert!(gun(&h), "drawn from then on");
    assert_eq!(registry::search("who can change my avatar", &super::open_of(&h.snap, None))[0].entry.id, "n4n0.avatar-gun");
}

/// New Year's Day is neither in Settings nor found by its search before its date, but for the owners of Orbiters; their switch turns it on and
/// leaves every choice of theirs as it was.
#[test]
fn new_year_s_day_is_there_on_the_day_and_before_it_for_the_owners() {
    if orbiters_core::new_year::State::now(&Settings::default(), false).here {
        return; // (That day itself: everybody has it.)
    }
    let mut h = Harness::new();
    let controls = |h: &Harness| h.state.seen_controls.iter().filter(|(card, ..)| *card == super::super::appearance::NEW_YEAR).map(|(_, key, _)| key.clone()).collect::<Vec<_>>();
    let found = |h: &Harness| registry::search("new year", &super::open_of(&h.snap, None)).iter().map(|f| f.entry.id).filter(|id| id.contains("new-year")).count();
    h.snap.settings.new_year.trial = false;
    h.open("appearance");
    assert_eq!(controls(&h), ["new-year-trial", "Show it now", "new-year"]);
    assert_eq!(found(&h), 3);
    // Their button for the thanks is found by what they are called, in the person's language too.
    let first = |h: &Harness, words: &str| registry::search(words, &super::open_of(&h.snap, None)).first().map(|f| f.entry.id);
    assert_eq!(first(&h, "thank you"), Some("appearance.new-year-thanks"));
    orbiters_i18n::in_language(orbiters_i18n::Language::Fr, || assert_eq!((first(&h, "merci"), first(&h, "thank you")), (Some("appearance.new-year-thanks"), Some("appearance.new-year-thanks"))));
    assert!(!h.snap.new_year().on, "only once it is turned on");
    let before = h.snap.settings.clone();
    h.snap.settings.new_year.trial = true;
    assert!(h.snap.new_year().on);
    assert!(h.snap.settings.appearance == before.appearance && h.snap.settings.orbit == before.orbit);
    // Another member, with the same settings file.
    h.snap.new_year_trial = false;
    assert_eq!(h.snap.new_year(), Default::default());
    h.settle();
    assert!(controls(&h).is_empty());
    assert_eq!(found(&h), 0);
}

/// The search lists what matches with its sub-tab; the arrows and Enter open one: its sub-tab shows, the search
/// clears, the setting comes into view and is lit. Escape clears the search.
/// DPG-10: with a search typed, every frame folded the words of every setting again: the search is made once for its text.
#[test]
fn a_search_is_made_once_for_its_text() {
    let mut h = Harness::new();
    h.settle();
    let frames = |h: &mut Harness| {
        for _ in 0..120 {
            h.frame(Vec::new());
        }
        let from = std::time::Instant::now();
        let made = crate::test_alloc::count(|| (0..60).for_each(|_| drop(h.frame(Vec::new()))));
        (made / 60, from.elapsed().as_secs_f64() * 1e6 / 60.0)
    };
    let (still, still_us) = frames(&mut h);
    h.state.stage_search("qqqq zzzz");
    let (searched, searched_us) = frames(&mut h);
    println!("Settings: {still} allocations, {still_us:.0} us a frame; a search that finds nothing: {searched}, {searched_us:.0} us");
    let one = crate::test_alloc::count(|| drop(registry::search("qqqq zzzz", &HERE)));
    println!("one search: {one} allocations");
    assert!(searched + one / 2 < still.max(one), "a frame with a search typed: {searched} allocations; without: {still}; a search: {one}");
}

#[test]
fn the_search_opens_a_setting_and_lights_it() {
    let mut h = Harness::new();
    h.open("account");
    h.state.stage_search("wake word");
    let out = h.settle();
    let texts = super::super::rest::texts(&out);
    assert!(texts.contains("matching settings") || texts.contains("matching setting"), "{texts}");
    assert!(texts.contains(Group::Voice.title()), "the result says its sub-tab: {texts}");
    // The search field has the keys: down once (to "Say Nano"'s or the next), back up, Enter.
    let id = h.state.search_id.expect("the search field");
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frame(Vec::new());
    h.key(egui::Key::ArrowDown);
    assert_eq!(h.state.active, 1);
    h.key(egui::Key::ArrowUp);
    assert_eq!(h.state.active, 0);
    let first = registry::search("wake word", &HERE)[0].entry;
    h.key(egui::Key::Enter);
    h.settle_a_little();
    assert_eq!(h.state.group(), first.group, "its sub-tab shows");
    assert!(h.state.query.is_empty(), "the search gave way");
    assert_eq!(h.state.found, Some(first.id), "said above the sub-tab");
    let lit = h.state.jump.and_then(|j| j.lit).expect("brought into view and lit");
    assert!(glow(h.time - lit) > 0.5);
    // Lit briefly: gone after three seconds.
    for _ in 0..200 {
        h.frame(Vec::new());
    }
    assert!(h.state.jump.is_none(), "the light went out");
    // Escape clears what is typed.
    h.state.stage_search("micro");
    h.frame(Vec::new());
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frame(Vec::new());
    h.key(egui::Key::Escape);
    assert!(h.state.query.is_empty());
}

impl Harness {
    fn settle_a_little(&mut self) {
        for _ in 0..12 {
            self.frame(Vec::new());
        }
    }
}

/// No result: what to try, and a way back.
#[test]
fn no_result_says_what_to_try() {
    let mut h = Harness::new();
    h.state.stage_search("qqqq zzzz");
    let texts = super::super::rest::texts(&h.settle());
    assert!(texts.contains("No matching settings"), "{texts}");
    assert!(texts.contains("Clear the search"));
}

/// Every link into Settings lands on its setting, in its sub-tab, and lights it.
#[test]
fn links_land_on_their_setting() {
    use super::super::Go;
    let mut h = Harness::new();
    for (go, id) in [(Go::VrchatAccount, "account.vrchat"), (Go::ExplorerPoints, "account.explorer-points"), (Go::Settings("n4n0.calls"), "n4n0.calls"), (Go::Settings("privacy.usage"), "privacy.usage")] {
        assert_eq!(go.setting(), Some(id));
        h.open(id);
        let entry = registry::entry(id).unwrap();
        assert_eq!(h.state.group(), entry.group, "{id}");
        assert!(h.state.jump.and_then(|j| j.lit).is_some(), "{id} was found and lit");
    }
    assert_eq!(Go::FreeSpace.setting(), None);
    // A sub-tab by its name, and nothing for what is none.
    assert!(h.state.open("vr", 0.0));
    assert_eq!(h.state.group(), Group::Vr);
    assert!(!h.state.open("no.such.setting", 0.0));
    // The N4N0 page's Settings button and its Calls card.
    assert_eq!(Go::Settings("n4n0").setting().and_then(Group::of_id), Some(Group::N4n0));
    // N4N0's assistant opens the window's Settings and N4N0 pages as before.
    assert_eq!(crate::controller::assistant::window_page("page:Settings"), Some("Settings"));
    assert_eq!(crate::controller::assistant::window_page("page:N4n0"), Some("N4n0"));
    // Every entry can be linked to.
    for e in ENTRIES {
        assert!(State::default().open(e.id, 0.0), "{}", e.id);
    }
}

/// The settings that moved from the N4N0 page save the same values as there: the same switch writes the same field.
#[test]
fn moved_settings_save_the_same_values() {
    let mut h = Harness::new();
    // Tall enough for every row of a sub-tab to be on screen.
    h.size = vec2(1280.0, 2600.0);
    let defaults = Settings::default();
    for (group, label, path, was) in [
        ("voice", "Wake word", "/n4n0/wake_word", defaults.n4n0.wake_word),
        ("voice", "Mute VRChat while I hold Talk", "/n4n0/mute_while_talking", defaults.n4n0.mute_while_talking),
        ("voice", "AI assistant", "/n4n0/assistant", defaults.n4n0.assistant),
        ("n4n0", "N4N0", "/n4n0/enabled", defaults.n4n0.enabled),
        ("n4n0", "Controller input", "/n4n0/controller_input", defaults.n4n0.controller_input),
        ("n4n0", "Controller button", "/n4n0/menu/button", defaults.n4n0.menu.button),
        ("n4n0", "Touch N4N0", "/n4n0/menu/touch", defaults.n4n0.menu.touch),
        ("n4n0", "Calls", "/n4n0/calls", true),
        ("app", "Reduce motion", "/reduce_motion", defaults.reduce_motion),
    ] {
        // (Bound in SteamVR: not there without it.)
        if label == "Controller button" && !orbiters_core::here::HERE.steam_vr {
            continue;
        }
        h.open(group);
        h.recorder.patches.lock().unwrap().clear();
        let row = h.row(label);
        // The switch is at the row's right end.
        h.press(pos2(row.right() - 22.0, row.center().y));
        let patches = h.patches();
        let value = patches.iter().find_map(|p| p.pointer(path).cloned());
        assert_eq!(value, Some(serde_json::Value::Bool(!was)), "{label}: {patches:?}");
    }
}

/// One region scrolls on each view (the owner's rule: never a scroll area inside another): Settings' page, and none
/// in any card it draws.
#[test]
fn each_view_has_one_scrolling_region() {
    let count = |source: &str| source.matches("ScrollArea::").count();
    assert_eq!(count(include_str!("settings.rs")), 1, "Settings scrolls once");
    for (name, source) in [
        ("settings_n4n0", include_str!("settings_n4n0.rs")),
        ("experimental", include_str!("experimental.rs")),
        ("beta_feedback", include_str!("beta_feedback.rs")),
        ("booster_card", include_str!("booster_card.rs")),
        ("translate_card", include_str!("translate_card.rs")),
        ("launch_card", include_str!("launch_card.rs")),
        ("vr_audio", include_str!("vr_audio.rs")),
        ("network", include_str!("network.rs")),
        ("mic_grid", include_str!("mic_grid.rs")),
        ("language_card", include_str!("language_card.rs")),
        ("perf_card", include_str!("perf_card.rs")),
        ("mic", include_str!("mic.rs")),
        ("form", include_str!("form.rs")),
        ("appearance", include_str!("appearance.rs")),
        ("appearance_looks", include_str!("appearance_looks.rs")),
    ] {
        assert_eq!(count(source), 0, "{name} has a scroll area inside Settings' own");
    }
    // The N4N0 tab's cards are Settings' since batch 1201 D (the tab is Social): they scroll with it.
    assert_eq!(count(include_str!("n4n0.rs")), 0, "the N4N0 tab's cards have a scroll area inside Settings' own");
}

/// In a window 900 wide the sub-tabs are a row and every row of every card stays inside the page.
#[test]
fn a_narrow_window_keeps_every_row_inside() {
    let mut h = Harness::new();
    h.size = vec2(900.0, 700.0);
    for group in registry::groups(&HERE) {
        h.open(group.id());
        for (card, label, r) in &h.state.seen {
            assert!(r.left() >= 0.0 && r.right() <= 900.0 - 24.0, "{group:?} › {card} › {label}: {r:?}");
        }
    }
}

/// In French and Japanese the sub-tabs, the cards and the results are in the language, and the search finds a setting
/// by its own name there, accents or not.
#[test]
fn settings_speak_the_language() {
    for language in [Language::Fr, Language::Ja] {
        in_language(language, || {
            let mut h = Harness::new();
            let texts = super::super::rest::texts(&h.open("voice"));
            assert!(texts.contains(Group::Voice.title()), "{language:?}: {texts}");
            assert!(!texts.contains("Voice & assistant"), "{language:?}");
            let wake = orbiters_i18n::tr("Wake word");
            h.state.stage_search(wake);
            let texts = super::super::rest::texts(&h.settle());
            assert!(texts.contains(wake), "{language:?}: {texts}");
        });
    }
}

/// REQUEST21 (Enzo: "a reset button for the smoothing values to put them back to the default ones that have been measured
/// to be matching vrchat the most"): Reset under the two sliders writes both back to the measured values (the defaults),
/// as the sliders write them, says so briefly, and is greyed once both are there.
#[cfg(not(target_os = "macos"))]
#[test]
fn reset_puts_the_menus_smoothing_back_to_the_values_measured_with_vrchat() {
    use orbiters_core::settings::OrbitSettings;
    orbiters_ui::widgets::watch_controls();
    let mut h = Harness::new();
    h.snap.settings.orbit.vr_smoothing_quick_menu_ms = 60.0;
    h.snap.settings.orbit.vr_smoothing_wheel_ms = 5.0;
    // Brought into view as the search would (it is under the card's other rows).
    h.open("vr.smoothing-reset");
    h.row("Reset the smoothing");
    let (r, on) = orbiters_ui::widgets::control(&h.ctx, "Reset").expect("Reset is drawn");
    assert!(on, "off the measured values: it takes a press");
    h.press(r.center());
    h.settle();
    let (quick, wheel) = OrbitSettings::measured_smoothing();
    let patch = h.patches().last().cloned().expect("a change written");
    assert_eq!(patch["orbit"]["vr_smoothing_quick_menu_ms"].as_f64(), Some(quick as f64), "{patch}");
    assert_eq!(patch["orbit"]["vr_smoothing_wheel_ms"].as_f64(), Some(wheel as f64), "{patch}");
    let (patched, left_out) = (*h.snap.settings).clone().patched(&patch);
    assert!(left_out.is_empty() && patched.orbit.smoothing_as_measured(), "{left_out:?}");
    // The service writes it: at the measured values, Reset is greyed.
    h.snap.settings.orbit.vr_smoothing_quick_menu_ms = quick;
    h.snap.settings.orbit.vr_smoothing_wheel_ms = wheel;
    h.settle();
    let (_, on) = orbiters_ui::widgets::control(&h.ctx, "Reset").expect("Reset is drawn");
    assert!(!on, "both at the measured values: nothing to reset");
}

impl Harness {
    fn settle_a_little_more(&mut self) -> egui::FullOutput {
        let mut out = self.frame(Vec::new());
        for _ in 0..20 {
            out = self.frame(Vec::new());
        }
        out
    }

    /// Moves the pointer to `at` (from just beside it, a real move), then leaves it there.
    fn park_pointer(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at - vec2(6.0, 0.0))]);
        self.frame(vec![Event::PointerMoved(at)]);
    }
}

/// Minor 1: a pointer left over a result never takes the lit result back from the arrows, and Enter opens the one the
/// arrows chose.
#[test]
fn a_parked_pointer_does_not_take_the_arrows_selection_back() {
    let mut h = Harness::new();
    h.open("account");
    h.state.stage_search("voice");
    h.settle();
    let found = registry::search("voice", &HERE);
    assert!(found.len() >= 3, "{}", found.len());
    // The pointer comes to rest over the third result: it lights it, as a move does.
    let third = h.state.result_rects[2];
    h.park_pointer(third.center());
    h.settle_a_little();
    assert_eq!(h.state.active, 2, "a pointer moving onto a result lights it");
    // The arrows take it from there, and keep it while the pointer stays where it is.
    let id = h.state.search_id.expect("the search field");
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frame(Vec::new());
    h.key(egui::Key::ArrowUp);
    assert_eq!(h.state.active, 1);
    h.settle_a_little();
    assert_eq!(h.state.active, 1, "the parked pointer took the selection back");
    h.key(egui::Key::Enter);
    h.settle_a_little();
    assert_eq!(h.state.found, Some(found[1].entry.id), "Enter opened the result the arrows chose");
}

/// Minor 1: the arrows bring the lit result into view in a short window.
#[test]
fn the_arrows_bring_the_lit_result_into_view() {
    let mut h = Harness::new();
    h.size = vec2(1280.0, 520.0);
    h.open("account");
    h.state.stage_search("vrchat");
    h.settle();
    let shown = h.state.result_rects.len();
    assert!(shown >= 8, "{shown} results");
    let id = h.state.search_id.expect("the search field");
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frame(Vec::new());
    for _ in 0..shown - 1 {
        h.key(egui::Key::ArrowDown);
    }
    h.settle_a_little();
    assert_eq!(h.state.active, shown - 1);
    let r = h.state.result_rects[shown - 1];
    assert!(r.bottom() <= 520.0 + 0.5 && r.top() >= 0.0, "the last result, lit by the arrows, is out of view: {r:?}");
}

/// The press of the button whose key starts with `start` among the controls drawn last frame.
fn press_control(h: &mut Harness, start: &str) -> bool {
    let Some((_, _, r)) = h.state.seen_controls.iter().find(|(_, k, _)| k.starts_with(start)).cloned() else { return false };
    h.press(r.center());
    h.settle_a_little();
    true
}

/// Minor 2: every line the service keeps of the worker's log can be reached: the last ones at once, older ones a press
/// of Show more at a time, in the page's one scroll.
#[test]
fn every_worker_log_line_is_reachable() {
    let mut h = Harness::new();
    h.size = vec2(1280.0, 6000.0);
    *h.recorder.worker.lock().unwrap() = Some((1..=400).map(|i| format!("worker line {i}")).collect());
    h.state.log_open = true;
    let texts = super::super::rest::texts(&h.open("app.about"));
    assert!(texts.contains("worker line 400") && texts.contains("worker line 361"), "the last lines");
    assert!(!texts.contains("worker line 360\n"));
    let mut presses = 0;
    while press_control(&mut h, "Show more (") {
        presses += 1;
        assert!(presses < 10);
    }
    let texts = super::super::rest::texts(&h.settle());
    assert!(texts.contains("worker line 1\n"), "the oldest line is reachable");
    assert!(presses >= 4, "{presses} presses");
}

/// The add-on, installed and running.
fn installed() -> crate::addon::shown::Part {
    crate::addon::shown::Part::Installed { version: "1.2.3".into(), run: crate::addon::shown::Run::Running, update: None }
}

/// Minor 2: every action the add-on keeps can be reached the same way.
#[test]
fn every_bridge_action_is_reachable() {
    let mut h = Harness::new();
    h.size = vec2(1280.0, 8000.0);
    h.snap.bridge.log = (1..=80).map(|i| crate::addon::shown::LogLine { at: 1_795_000_000 + i, text: format!("made-up action {i}"), ok: true }).collect();
    let texts = super::super::rest::texts(&h.open("vrchat.bridge"));
    assert!(texts.contains("made-up action 80"), "the last action: {texts}");
    assert!(!texts.contains("made-up action 1\n"), "the last actions only");
    let mut presses = 0;
    while press_control(&mut h, "Show more (") {
        presses += 1;
        assert!(presses < 10);
    }
    let texts = super::super::rest::texts(&h.settle());
    assert!(texts.contains("made-up action 1\n"), "the oldest action is reachable");
}

/// What agents may do is the person's to say: off until switched on, each press is the app's to hear, and what waits for their
/// answer is first.
#[test]
fn what_agents_may_do_is_switched_and_answered_in_the_card() {
    use crate::addon::shown::{Class, Command, Consent, Outcome, Request, Status, Use};
    let mut h = Harness::new();
    h.size = vec2(1280.0, 8000.0);
    h.snap.bridge = Status { part: installed(), allowed: true, listening: true, ..Default::default() };
    h.snap.settings.experimental.vrchat_bridge = true;
    h.snap.addon_consent = Consent {
        allowed: vec![Class::Labels],
        requests: vec![Request { id: 7, class: Class::Publish, about: "made-up picture".into(), items: (0..9).map(|i| crate::addon::shown::Item { name: format!("made-up {i}.png"), folder: format!("C:/made-up {i}"), bytes: 1_500_000, at: 0 }).collect(), at: 1_795_000_000 }],
        uses: vec![Use { at: 1_795_000_000, class: Class::Labels, about: "made-up label".into(), outcome: Outcome::Stopped, id: 1 }],
        held: false,
    };
    let texts = super::super::rest::texts(&h.open("vrchat.bridge"));
    // verify3-r24 B5: every file it is about, each told from another.
    for i in 0..9 {
        assert!(texts.contains(&format!("made-up {i}.png
C:/made-up {i}  ·  1.5 MB")), "{i}: {texts}");
    }
    for said in ["An agent asks you: made-up picture", "What agents may do", "Make private instances", "Label worlds", "Publish to Orbiters", "Delete its own pictures' files", "Switch Orbiters' environment", "Share your VRChat pictures", "made-up label (called off)"] {
        assert!(texts.contains(said), "{said}: {texts}");
    }
    assert!(h.unclaimed(Group::Vrchat).is_empty(), "{:?}", h.unclaimed(Group::Vrchat));
    // verify2-r24 M4: Stop comes before what is asked, whatever the bridge says of itself.
    h.snap.bridge.listening = false;
    let off = super::super::rest::texts(&h.open("vrchat.bridge"));
    let at = |text: &str| off.find(text).unwrap_or_else(|| panic!("{text}: {off}"));
    assert!(at("Stop: take back control") < at("An agent asks you: made-up picture"));
    h.snap.bridge.listening = true;
    assert!(press_control(&mut h, "Refuse"));
    assert!(press_control(&mut h, "Allow once"));
    let asked = h.recorder.bridge.lock().unwrap().clone();
    assert_eq!(asked.iter().filter(|c| matches!(c, Command::Answer { .. })).collect::<Vec<_>>(), [&Command::Answer { request: 7, allow: false }, &Command::Answer { request: 7, allow: true }]);
}

/// A build without the add-on: its card says so, to those who have it, and offers only what is left of it here. Every row
/// and control of it is a setting's or an action's, as everywhere; a search finds that card and nothing of the other one.
#[test]
fn without_the_bridge_its_card_says_so_and_offers_only_what_is_left_of_it() {
    use crate::addon::front_door::clients::{Client, ClientStatus, Old, Registration};
    use crate::addon::shown::{Part, Status};
    let absent = Status { part: Part::None, allowed: true, ..Default::default() };
    let mut h = Harness::new();
    h.size = vec2(1280.0, 8000.0);
    h.snap.bridge = absent.clone();
    let texts = super::super::rest::texts(&h.open("vrchat.bridge-absent"));
    assert!(texts.contains("No VRChat bridge is available for this Orbiters - N4N0 today."), "{texts}");
    for promise in ["Lets an agent", "Token", "Address", "Taking over", "Recent actions", "Turn off", "Remove", "Add to", "Terms of Service forbid"] {
        assert!(!texts.contains(promise), "{promise}: {texts}");
    }
    assert!(h.unclaimed(Group::Vrchat).is_empty(), "{:?}", h.unclaimed(Group::Vrchat));
    let open = super::open_of(&h.snap, None);
    let found = |q: &str| registry::search(q, &open).iter().map(|r| r.entry.id).collect::<Vec<_>>();
    assert!(found("bridge").contains(&"vrchat.bridge-absent") && !found("bridge").contains(&"vrchat.bridge"), "{:?}", found("bridge"));
    assert!(!found("token").iter().any(|id| id.starts_with("vrchat.bridge")), "{:?}", found("token"));
    // Something of it left on this computer, whoever is signed in: turned off, taken away.
    let client = |client, registration| ClientStatus { client, registration, busy: false, note: None, failed: false };
    h.snap.bridge = Status {
        allowed: false,
        listening: true,
        clients: vec![client(Client::ClaudeCode, Registration::Added), client(Client::Codex, Registration::Outdated(Old::Address))],
        ..absent.clone()
    };
    let texts = super::super::rest::texts(&h.open("vrchat.bridge-absent"));
    assert!(texts.contains("Turn off") && texts.matches("Remove").count() == 2 && !texts.contains("Update"), "{texts}");
    assert!(texts.contains("is told that it is not installed") && !texts.contains("Token"), "{texts}");
    assert!(h.unclaimed(Group::Vrchat).is_empty(), "{:?}", h.unclaimed(Group::Vrchat));
    h.snap.bridge = Status { keys_unreadable: true, problem: Some("made-up".into()), ..absent };
    let texts = super::super::rest::texts(&h.open("vrchat.bridge-absent"));
    assert!(texts.contains("Reset the token") && texts.contains("Turn off") && !texts.contains("is told that it is not installed"), "closed, nobody is told: {texts}");
    assert!(h.unclaimed(Group::Vrchat).is_empty(), "{:?}", h.unclaimed(Group::Vrchat));
    // Off, and not listening: an entry left is taken away here, and nothing says more than is true.
    h.snap.bridge = Status { part: Part::None, saved: true, clients: vec![client(Client::ClaudeCode, Registration::Added)], ..Default::default() };
    let texts = super::super::rest::texts(&h.open("vrchat.bridge-absent"));
    assert!(texts.contains("Remove") && texts.contains("does not answer") && !texts.contains("told that it is not installed") && !texts.contains("Turn off"), "{texts}");
    assert!(h.unclaimed(Group::Vrchat).is_empty(), "{:?}", h.unclaimed(Group::Vrchat));
    // Nothing of it, and an account without it: no trace.
    h.snap.bridge = Status { part: Part::None, ..Default::default() };
    let open = super::open_of(&h.snap, None);
    assert!(!open.bridge && !open.bridge_absent);
    assert!(!super::super::rest::texts(&h.open("vrchat")).contains("VRChat bridge"));
}

/// At the smallest window (1040 wide, the sidebar's 232 points off: 808 for the page), in English and French, every
/// row leaves its text the room a row needs beside its control, every control stays in the room its row gave it, and
/// nothing goes past the page.
#[test]
fn every_control_fits_at_the_smallest_window() {
    let mut wrong = Vec::new();
    for language in [Language::En, Language::Fr] {
        in_language(language, || {
            let mut h = Harness::new();
            h.size = vec2(808.0, 700.0);
            for group in registry::groups(&HERE) {
                h.open(group.id());
                for (label, control, text_w) in &h.state.seen_fields {
                    if *text_w < 120.0 {
                        wrong.push(format!("{language:?} {group:?}: the row {label:?} leaves its text {text_w:.0} pt beside its control"));
                    }
                    for (_, key, r) in h.state.seen_controls.iter().filter(|(_, _, r)| control.contains(r.center())) {
                        if r.left() < control.left() - 0.5 {
                            wrong.push(format!("{language:?} {group:?}: {key:?} in {label:?} runs {:.0} pt over its row's text", control.left() - r.left()));
                        }
                    }
                }
                for (card, key, r) in &h.state.seen_controls {
                    if r.left() < 0.0 || r.right() > 808.0 - 24.0 {
                        wrong.push(format!("{language:?} {group:?} › {card}: {key:?} goes past the page: {r:?}"));
                    }
                }
            }
        });
    }
    assert!(wrong.is_empty(), "{} controls do not fit:\n{}", wrong.len(), wrong.join("\n"));
}

// ---- verify2-r21 m1 / Major 10: every dependency in each of its states; persisting controls; rows with two settings ----

/// What hides `e` here, said in English, or nothing when it shows.
fn hint_of(e: &registry::Entry, snap: &Snapshot) -> Option<&'static str> {
    super::hidden_by(e, snap).map(|(_, when)| when)
}

/// The settings that need another to show, every one of them, by id: the count is exact, so a dependency added or lost
/// without its states below fails here.
const DEPENDENT: [&str; 63] = [
    "appearance.palette",
    "appearance.accent",
    "appearance.own-accent",
    "appearance.surfaces",
    "appearance.menus",
    "appearance.font",
    "appearance.own-font",
    "appearance.background",
    "appearance.corners",
    "appearance.frames",
    "appearance.elements",
    "appearance.glass",
    "appearance.retro-color",
    "appearance.retro-pictures",
    "appearance.background-colors",
    "appearance.background-style",
    "appearance.background-grain",
    "appearance.see-blur",
    "appearance.see-darkness",
    "appearance.motion",
    "appearance.picture",
    "appearance.rain",
    "appearance.speed",
    "appearance.filter",
    "appearance.filter-opacity",
    "appearance.blur",
    "account.explorer-points",
    "n4n0.afk-message",
    "n4n0.direct-calls",
    "n4n0.call-ring",
    "n4n0.call-ring-volume",
    "n4n0.player-design",
    "n4n0.player-light-strength",
    "vr.wheel-left",
    "vr.wheel-right",
    "vr.motion",
    "vr.pages-on-hand",
    "vr.smoothing-quick-menu",
    "vr.smoothing-wheel",
    "vr.smoothing-reset",
    "vr.wheel-hold",
    "vr.closing-color",
    "vr.camera-find",
    "vr.frame-clock",
    "vr.camera-grab-reposition",
    "vr.camera-line-up",
    "vr.watch-hand",
    "vr.walk-strength",
    "vr.walk-driver",
    "vr.avatar-speaks",
    "vr.avatar-face",
    "privacy.steamvr-microphone",
    "capture.voice-mic",
    "vrchat.priority",
    "vrchat.main-thread",
    "vrchat.frame-cap",
    "vrchat.video-decoding",
    "vrchat.tiny-window",
    "vrchat.perf-hint-mute",
    "translate.server",
    "translate.model",
    "translate.orbiters-agreement",
    "app.every_nightly",
];

#[test]
fn the_settings_that_need_another_are_exactly_these() {
    let mut declared: Vec<&str> = ENTRIES.iter().filter(|e| e.needs.is_some()).map(|e| e.id).collect();
    declared.sort_unstable();
    let mut expected = DEPENDENT.to_vec();
    expected.sort_unstable();
    assert_eq!(declared, expected, "{} declared", declared.len());
}

/// One state of a dependency: its name, how to put the made-up state in it, and whether the setting shows then (with
/// the English of what the search says while it does not).
type DepState = (&'static str, fn(&mut Harness), Option<&'static str>);

fn signed_in(h: &mut Harness) {
    h.snap.account.state = AccountState::SignedIn { username: "TestMember".into() };
}

/// The states of what one of the window's themes has: `shown` in Normal, Retro, Pixel art and ASCII.
fn of_themes(said: &'static str, shown: [bool; 4]) -> Vec<DepState> {
    use orbiters_core::appearance::WindowTheme;
    let set: [(&'static str, fn(&mut Harness)); 4] = [
        ("Normal", |h| h.snap.settings.appearance.theme = Some(WindowTheme::Normal)),
        ("Retro", |h| h.snap.settings.appearance.theme = Some(WindowTheme::Retro)),
        ("Pixel art", |h| h.snap.settings.appearance.theme = Some(WindowTheme::PixelArt)),
        ("ASCII", |h| h.snap.settings.appearance.theme = Some(WindowTheme::Ascii)),
    ];
    set.into_iter().zip(shown).map(|((name, set), shows)| (name, set, (!shows).then_some(said))).collect()
}

fn of_theme(retro: bool) -> Vec<DepState> {
    of_themes(if retro { "Shown with the Retro theme" } else { "Shown with the Normal theme" }, [!retro, retro, false, false])
}

/// The states of the colours and the background: Pixel art and ASCII are drawn in them, and so are the panels beside VRChat's menus while
/// the window is in Retro.
fn of_look() -> Vec<DepState> {
    of_themes("Shown with the Normal theme", [true, orbiters_core::here::HERE.around(), true, true])
}

/// The states of what the window has while the desktop shows through it, on a system that can.
fn of_see_through() -> Vec<DepState> {
    use orbiters_core::appearance::Background;
    let can = crate::see_through::can().see_through;
    vec![
        ("see-through", |h| h.snap.settings.appearance.background = Background::SeeThrough, (!can).then_some("Shown with the See-through background")),
        ("a scene", |h| h.snap.settings.appearance.background = Background::KoiPond, Some("Shown with the See-through background")),
    ]
}

/// And of the font, which ASCII has of its own.
fn of_font() -> Vec<DepState> {
    let around = orbiters_core::here::HERE.around();
    of_themes("Shown with the Normal theme", [true, around, true, around])
}

/// The states of what shows under Calls.
fn under_calls() -> Vec<DepState> {
    vec![
        ("calls open, on", |h| { h.snap.n4n0.calls.link = crate::state::CallLink::Off; h.snap.settings.n4n0.calls = true; }, None),
        ("calls open, off", |h| { h.snap.n4n0.calls.link = crate::state::CallLink::Off; h.snap.settings.n4n0.calls = false; }, Some("Shown when Calls is on")),
        // Not open to this account: Calls is on and greyed, nothing to turn on.
        ("not open to the account, Calls on", |h| { h.snap.n4n0.calls.link = crate::state::CallLink::ComingSoon; h.snap.settings.n4n0.calls = true; }, Some("Coming soon: calls aren't open for your account yet")),
        ("not open to the account, Calls off", |h| { h.snap.n4n0.calls.link = crate::state::CallLink::ComingSoon; h.snap.settings.n4n0.calls = false; }, Some("Coming soon: calls aren't open for your account yet")),
    ]
}

/// Every dependency, in each of its states: the account's (signed in, out, offline, expired), calls not open to this
/// account with Calls on or off, each translator with and without models, an agreement given or not, a hint or none.
fn dependency_states() -> Vec<(&'static str, Vec<DepState>)> {
    use orbiters_core::settings::TranslateProvider as P;
    use orbiters_core::appearance::{Background, Fill};
    vec![
        ("appearance.palette", of_look()),
        ("appearance.accent", of_look()),
        ("appearance.own-accent", of_look()),
        ("appearance.surfaces", of_look()),
        ("appearance.menus", of_look()),
        ("appearance.font", of_font()),
        ("appearance.own-font", of_font()),
        ("appearance.background", of_look()),
        ("appearance.corners", of_theme(false)),
        ("appearance.frames", of_theme(false)),
        ("appearance.elements", of_theme(false)),
        ("appearance.retro-color", of_theme(true)),
        ("appearance.retro-pictures", of_theme(true)),
        ("appearance.background-colors", vec![("a background", |h| h.snap.settings.appearance.background = Background::Grainient, None), ("none", |h| h.snap.settings.appearance.background = Background::None, Some("Shown with a background")), ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), Some("Shown with an animated background"))]),
        (
            "appearance.background-style",
            vec![
                ("a background", |h| h.snap.settings.appearance.background = Background::KoiPond, None),
                ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), None),
                ("none", |h| h.snap.settings.appearance.background = Background::None, Some("Shown with a background")),
            ],
        ),
        ("appearance.see-blur", of_see_through()),
        ("appearance.see-darkness", of_see_through()),
        (
            "appearance.background-grain",
            vec![
                ("pixel art", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.background_style) = (Background::KoiPond, Some(orbiters_core::appearance::BackgroundStyle::PixelArt)), None),
                ("no style", |h| h.snap.settings.appearance.background = Background::KoiPond, Some("Shown with the Pixel art or ASCII style")),
            ],
        ),
        (
            "appearance.rain",
            vec![
                ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), None),
                ("a scene", |h| h.snap.settings.appearance.background = Background::KoiPond, Some("Shown with a picture of your own as the background")),
            ],
        ),
        (
            "appearance.motion",
            vec![
                ("one's own picture in the rain", |h| {
                    let a = &mut h.snap.settings.appearance;
                    (a.background, a.picture, a.custom.rain) = (Background::Picture, "0123456789abcdef.jpg".into(), true);
                }, None),
                ("a background", |h| h.snap.settings.appearance.background = Background::LeafShadow, None),
                ("none", |h| h.snap.settings.appearance.background = Background::None, Some("Shown with a background")),
                ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), Some("Shown with an animated background")),
                // Batch 1232: a video of one's own moves, by the same rules.
                ("one's own video", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.mp4".into()), None),
            ],
        ),
        (
            "appearance.speed",
            vec![
                ("one's own video", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.mp4".into()), None),
                ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), Some("Shown with a video of your own as the background")),
                ("a scene", |h| h.snap.settings.appearance.background = Background::WoolStitches, Some("Shown with a video of your own as the background")),
            ],
        ),
        (
            "appearance.filter",
            vec![
                ("one's own video", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.mp4".into()), None),
                ("a scene", |h| h.snap.settings.appearance.background = Background::WoolStitches, Some("Shown with a picture of your own as the background")),
            ],
        ),
        (
            "appearance.filter-opacity",
            vec![
                ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), None),
                ("none", |h| h.snap.settings.appearance.background = Background::None, Some("Shown with a picture of your own as the background")),
            ],
        ),
        // The glass's controls show while either of the two that can be of glass is.
        (
            "appearance.glass",
            vec![
                ("frames of glass", |h| (h.snap.settings.appearance.frames, h.snap.settings.appearance.elements) = (Some(Fill::Glass), Some(Fill::Plain)), None),
                ("elements of glass", |h| (h.snap.settings.appearance.frames, h.snap.settings.appearance.elements) = (Some(Fill::Plain), Some(Fill::Glass)), None),
                ("nothing of glass", |h| (h.snap.settings.appearance.frames, h.snap.settings.appearance.elements) = (Some(Fill::Plain), Some(Fill::Plain)), Some("Shown while something is made of Glass")),
            ],
        ),
        (
            "appearance.blur",
            vec![
                ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), None),
                ("a scene", |h| h.snap.settings.appearance.background = Background::Grainient, Some("Shown with a picture of your own as the background")),
            ],
        ),
        // Batch 1129 E3: a picture of one's own has its own row, and neither colours nor motion.
        (
            "appearance.picture",
            vec![
                ("one's own picture", |h| (h.snap.settings.appearance.background, h.snap.settings.appearance.picture) = (Background::Picture, "0123456789abcdef.jpg".into()), None),
                ("a scene", |h| h.snap.settings.appearance.background = Background::Grainient, Some("Shown with a picture of your own as the background")),
            ],
        ),
        (
            "account.explorer-points",
            vec![
                ("signed in", signed_in as fn(&mut Harness), None),
                ("offline, known", |h| h.snap.account.state = AccountState::Offline { username: Some("TestMember".into()) }, None),
                ("signed out", |h| h.snap.account.state = AccountState::SignedOut, Some("Shown once you are signed in to Orbiters")),
                ("sign-in expired", |h| h.snap.account.state = AccountState::Expired { username: Some("TestMember".into()) }, Some("Shown once you are signed in to Orbiters")),
            ],
        ),
        ("n4n0.afk-message", vec![("AFK on", |h| h.snap.settings.n4n0.afk_message_enabled = true, None), ("AFK off", |h| h.snap.settings.n4n0.afk_message_enabled = false, Some("Shown when AFK message is on"))]),
        ("n4n0.direct-calls", under_calls()),
        ("n4n0.call-ring", under_calls()),
        ("n4n0.call-ring-volume", under_calls()),
        ("n4n0.player-design", vec![("several designs", |_| {}, None), ("one design", |h| h.snap.n4n0.player_designs = false, Some("This avatar has no other design of the player. Choose more in My Avatar and upload it again."))]),
        (
            "n4n0.player-light-strength",
            vec![
                ("room light on", |h| h.snap.settings.n4n0.player_room_light = true, None),
                ("room light off", |h| h.snap.settings.n4n0.player_room_light = false, Some("Shown when Light the room with the video is on")),
                ("no avatar light, room light on", |h| h.snap.n4n0.player_light = false, Some("This avatar cannot light the room. In My Avatar, update N4N0, enable Light and upload the avatar again.")),
                ("no avatar light, room light off", |h| { h.snap.n4n0.player_light = false; h.snap.settings.n4n0.player_room_light = false; }, Some("This avatar cannot light the room. In My Avatar, update N4N0, enable Light and upload the avatar again.")),
                // The manual lamp greys the slider, but its saved strength stays visible.
                ("manual lamp on", |h| h.snap.n4n0.light = Some(crate::state::N4n0Light { on: true, color: 1, level: 0.6 }), None),
            ],
        ),
        ("vr.wheel-left", vec![("on", |_| {}, None), ("off", |h| h.snap.settings.orbit.wheel = false, Some("Shown when Around VRChat's wheel is on"))]),
        ("vr.wheel-right", vec![("on", |_| {}, None), ("off", |h| h.snap.settings.orbit.wheel = false, Some("Shown when Around VRChat's wheel is on"))]),
        ("vr.smoothing-wheel", vec![("on", |_| {}, None), ("off", |h| h.snap.settings.orbit.wheel = false, Some("Shown when Around VRChat's wheel is on"))]),
        ("vr.smoothing-quick-menu", vec![("on", |_| {}, None), ("off", |h| h.snap.settings.orbit.quick_menu = false, Some("Shown when Around the Quick Menu is on"))]),
        ("vr.pages-on-hand", vec![("on", |_| {}, None), ("off", |h| h.snap.settings.orbit.quick_menu = false, Some("Shown when Around the Quick Menu is on"))]),
        ("vr.motion", vec![("on", |_| {}, None), ("off", |h| (h.snap.settings.orbit.wheel, h.snap.settings.orbit.quick_menu) = (false, false), Some("Shown when N4N0 is around VRChat's wheel or its Quick Menu")), ("the wheel alone", |h| h.snap.settings.orbit.quick_menu = false, None), ("the Quick Menu alone", |h| h.snap.settings.orbit.wheel = false, None)]),
        ("vr.smoothing-reset", vec![("on", |_| {}, None), ("off", |h| (h.snap.settings.orbit.wheel, h.snap.settings.orbit.quick_menu) = (false, false), Some("Shown when N4N0 is around VRChat's wheel or its Quick Menu")), ("the wheel alone", |h| h.snap.settings.orbit.quick_menu = false, None), ("the Quick Menu alone", |h| h.snap.settings.orbit.wheel = false, None)]),
        ("vr.wheel-hold", vec![("on", |_| {}, None), ("off", |h| (h.snap.settings.orbit.wheel, h.snap.settings.orbit.quick_menu) = (false, false), Some("Shown when N4N0 is around VRChat's wheel or its Quick Menu")), ("the wheel alone", |h| h.snap.settings.orbit.quick_menu = false, None), ("the Quick Menu alone", |h| h.snap.settings.orbit.wheel = false, None)]),
        (
            "vr.closing-color",
            vec![
                ("fire", |h| h.snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::Fire, None),
                ("none", |h| h.snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::None, Some("Shown when Closing effect is “Fire”")),
                ("dust", |h| h.snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::Dust, Some("Shown when Closing effect is “Fire”")),
                ("a firework", |h| h.snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::Peony, Some("Shown when Closing effect is “Fire”")),
            ],
        ),
        ("vr.camera-grab-reposition", vec![("tiles on", |h| h.snap.settings.orbit.camera_tiles = true, None), ("tiles off", |h| h.snap.settings.orbit.camera_tiles = false, Some("Shown when Around the camera is on"))]),
        ("vr.camera-find", vec![("tiles on", |h| h.snap.settings.orbit.camera_tiles = true, None), ("tiles off", |h| h.snap.settings.orbit.camera_tiles = false, Some("Shown when Around the camera is on"))]),
        ("vr.frame-clock", vec![("tiles on", |h| h.snap.settings.orbit.camera_tiles = true, None), ("tiles off", |h| h.snap.settings.orbit.camera_tiles = false, Some("Shown when Around the camera is on"))]),
        ("vr.camera-line-up", vec![("tiles on", |h| h.snap.settings.orbit.camera_tiles = true, None), ("tiles off", |h| h.snap.settings.orbit.camera_tiles = false, Some("Shown when Around the camera is on"))]),
        ("vr.watch-hand", vec![("watch on", |h| h.snap.settings.floating.watch = true, None), ("watch off", |h| { h.snap.settings.floating.watch = false; h.snap.settings.floating.screen.button = false; }, Some("Shown when On your wrist is on"))]),
        ("vr.walk-strength", vec![("walk on", |h| h.snap.settings.walk_boost.enabled = true, None), ("walk off", |h| h.snap.settings.walk_boost.enabled = false, Some("Shown when Walk boost is on"))]),
        ("vr.walk-driver", vec![("walk on", |h| h.snap.settings.walk_boost.enabled = true, None), ("walk off", |h| h.snap.settings.walk_boost.enabled = false, Some("Shown when Walk boost is on"))]),
        ("vr.avatar-speaks", vec![("avatar on", |h| h.snap.settings.avatar_in_vr = true, None), ("avatar off", |h| h.snap.settings.avatar_in_vr = false, Some("Shown when Your avatar in SteamVR is on"))]),
        ("vr.avatar-face", vec![("avatar on", |h| h.snap.settings.avatar_in_vr = true, None), ("avatar off", |h| h.snap.settings.avatar_in_vr = false, Some("Shown when Your avatar in SteamVR is on"))]),
        ("privacy.steamvr-microphone", vec![("avatar on", |h| h.snap.settings.avatar_in_vr = true, None), ("avatar off", |h| h.snap.settings.avatar_in_vr = false, Some("Shown when Your avatar in SteamVR is on"))]),
        ("capture.voice-mic", vec![("voice on", |h| h.snap.settings.performance.record_mic = true, None), ("voice off", |h| h.snap.settings.performance.record_mic = false, Some("Shown when Your voice is on"))]),
        ("vrchat.priority", vec![("options on", |h| h.snap.settings.launch.performance = true, None), ("options off", |h| h.snap.settings.launch.performance = false, Some("Shown when Performance launch options is on"))]),
        ("vrchat.main-thread", vec![("options on", |h| h.snap.settings.launch.performance = true, None), ("options off", |h| h.snap.settings.launch.performance = false, Some("Shown when Performance launch options is on"))]),
        ("vrchat.frame-cap", vec![("options on", |h| h.snap.settings.launch.performance = true, None), ("options off", |h| h.snap.settings.launch.performance = false, Some("Shown when Performance launch options is on"))]),
        ("vrchat.video-decoding", vec![("options on", |h| h.snap.settings.launch.performance = true, None), ("options off", |h| h.snap.settings.launch.performance = false, Some("Shown when Performance launch options is on"))]),
        ("vrchat.tiny-window", vec![("options on", |h| h.snap.settings.launch.performance = true, None), ("options off", |h| h.snap.settings.launch.performance = false, Some("Shown when Performance launch options is on"))]),
        (
            "vrchat.perf-hint-mute",
            vec![
                ("a hint", |h| { h.snap.perf.set(crate::perf::PerfView { hint: Some(crate::perf::Hint { key: "reconstruct_gpu".into(), part: None }), report: None }); }, None),
                ("no hint", |h| { h.snap.perf.set(crate::perf::PerfView::default()); }, Some("Shown while N4N0 has a performance hint for you")),
            ],
        ),
        (
            "translate.server",
            vec![
                ("AI server", |h| h.snap.settings.translate.provider = P::Address, None),
                ("this computer", |h| h.snap.settings.translate.provider = P::ThisComputer, Some("Shown when Translator is “AI server”")),
                ("Orbiters", |h| h.snap.settings.translate.provider = P::Orbiters, Some("Shown when Translator is “AI server”")),
            ],
        ),
        (
            "translate.model",
            vec![
                ("AI server with models", |h| { h.snap.settings.translate.provider = P::Address; models(h, true); }, None),
                ("this computer with models", |h| { h.snap.settings.translate.provider = P::ThisComputer; models(h, true); }, None),
                ("AI server, no model yet", |h| { h.snap.settings.translate.provider = P::Address; models(h, false); }, Some("Shown once the AI app or server offers models")),
                ("this computer, no model yet", |h| { h.snap.settings.translate.provider = P::ThisComputer; models(h, false); }, Some("Shown once the AI app or server offers models")),
                ("Orbiters, models listed", |h| { h.snap.settings.translate.provider = P::Orbiters; models(h, true); }, Some("Not with Orbiters as the translator")),
            ],
        ),
        (
            "translate.orbiters-agreement",
            vec![
                ("Orbiters, not agreed", |h| { h.snap.settings.translate.provider = P::Orbiters; agreed(h, false); }, None),
                ("Orbiters, agreed", |h| { h.snap.settings.translate.provider = P::Orbiters; agreed(h, true); }, Some("Already agreed to")),
                ("AI server", |h| { h.snap.settings.translate.provider = P::Address; agreed(h, false); }, Some("Shown when Translator is “Orbiters”")),
                ("this computer", |h| { h.snap.settings.translate.provider = P::ThisComputer; agreed(h, false); }, Some("Shown when Translator is “Orbiters”")),
            ],
        ),
        (
            "app.every_nightly",
            vec![
                ("nightly, off", |h| updates(h, true, orbiters_update::channels::NIGHTLY, false), None),
                ("nightly, on", |h| updates(h, true, orbiters_update::channels::NIGHTLY, true), None),
                // Still there after a move to Stable while on, so it can be turned off.
                ("stable, on", |h| updates(h, true, orbiters_update::STABLE, true), None),
                ("stable, off", |h| updates(h, true, orbiters_update::STABLE, false), Some("Shown on the Nightly update channel")),
                ("a build that does not update itself", |h| updates(h, false, orbiters_update::channels::NIGHTLY, false), Some("Shown in installed builds that update themselves")),
            ],
        ),
    ]
}

fn updates(h: &mut Harness, enabled: bool, channel: &str, every_nightly: bool) {
    h.snap.update.enabled = enabled;
    h.snap.update.channel = channel.to_string();
    h.snap.settings.update_channel = Some(channel.to_string());
    h.snap.settings.every_nightly = every_nightly;
}

fn models(h: &mut Harness, some: bool) {
    let models = if some { vec!["made-up-model".to_string()] } else { Vec::new() };
    h.snap.translate.set(crate::state::TranslateStatus { models, ..Default::default() });
}

fn agreed(h: &mut Harness, yes: bool) {
    h.snap.settings.translate.orbiters_agreed = yes;
    h.snap.settings.translate.orbiters_agreed_window = yes;
}

/// Each dependency in each of its states: shown exactly when its condition holds; while it does not, not drawn, the
/// search says the condition that is actually unmet, and a result leads to (and lights) the setting that shows it.
#[test]
fn every_dependency_in_each_of_its_states() {
    let states = dependency_states();
    let mut covered: Vec<&str> = states.iter().map(|(id, _)| *id).collect();
    covered.sort_unstable();
    let mut all = DEPENDENT.to_vec();
    all.sort_unstable();
    assert_eq!(covered, all, "every dependency has its states here");
    let mut wrong = Vec::new();
    for (id, cases) in states {
        let Some(e) = registry::entry(id) else {
            wrong.push(format!("{id} is no entry"));
            continue;
        };
        for (name, set, said) in cases {
            let mut h = Harness::new();
            set(&mut h);
            h.open(e.group.id());
            let drawn = h.state.seen.iter().any(|(c, label, _)| *c == e.card && e.has_row(label))
                || h.state.seen_controls.iter().any(|(c, k, _)| *c == e.card && e.controls.contains(&k.as_str()));
            // What this computer cannot have (a Mac: the headset's, translation, VRChat's launch options) is never drawn, whatever its parent says.
            if !super::open_of(&h.snap, None).lets(e.gate) {
                if drawn {
                    wrong.push(format!("{id} ({name}): drawn, where its gate is closed on this computer"));
                }
                continue;
            }
            let hint = hint_of(e, &h.snap);
            if hint != said {
                wrong.push(format!("{id} ({name}): the search says {hint:?}, expected {said:?}"));
            }
            if drawn != said.is_none() {
                wrong.push(format!("{id} ({name}): drawn {drawn}, expected {}", said.is_none()));
            }
            if said.is_some() {
                let parent = e.needs.map(|n| n.parent).unwrap_or_default();
                let target = target_of(e, &h.snap).id;
                if target != parent {
                    wrong.push(format!("{id} ({name}): a result leads to {target}, not {parent}"));
                }
                // The setting that shows it is drawn, to be lit.
                let p = registry::entry(parent).expect("parent");
                // (On a page of its own for the microphone in Privacy: the result opens that one.)
                if p.group != e.group {
                    h.open(parent);
                }
                let shown = h.state.seen.iter().any(|(c, label, _)| *c == p.card && p.has_row(label))
                    || h.state.seen_controls.iter().any(|(c, k, _)| *c == p.card && p.controls.contains(&k.as_str()))
                    || (p.whole && h.state.seen_cards.iter().any(|(c, _)| *c == p.card));
                if !shown {
                    wrong.push(format!("{id} ({name}): {parent}, which shows it, is not drawn"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// A result for each choice of a theme brings it into view and lights it; with the other theme, the themes' own row.
#[test]
fn a_themes_choices_are_lit_or_the_way_to_them_is() {
    for (retro, theme) in [(false, 0), (true, 1)] {
        for id in ["appearance.theme", "appearance.corners", "appearance.frames", "appearance.elements", "appearance.retro-color", "appearance.retro-pictures"] {
            let mut h = Harness::new();
            (of_theme(retro)[theme].1)(&mut h);
            h.open(id);
            h.settle_a_little();
            let shows = id == "appearance.theme" || id.contains("retro") == retro;
            let jump = h.state.jump.expect("something is lit");
            assert_eq!(jump.id, if shows { id } else { "appearance.theme" }, "retro {retro}: {id}");
            assert!(jump.lit.is_some(), "retro {retro}: {id} is found and brought into view");
        }
    }
}

/// Controls that keep a choice are settings, found by the search, never "actions that change no setting": Don't tell
/// me again (a hint muted for good) and I agree (the agreement for translation by Orbiters).
#[test]
fn controls_that_keep_a_choice_are_settings() {
    for (card, key, id) in [
        ("Performance report", "Don't tell me again", "vrchat.perf-hint-mute"),
        (registry::CARD_TRANSLATION, "I agree", "translate.orbiters-agreement"),
        // The booster's question about its last level: both answers write the level.
        ("FPS booster", "Show me how", "vrchat.booster"),
        ("FPS booster", "Stay on Picture", "vrchat.booster"),
    ] {
        assert!(!registry::is_action(card, key), "{key:?} keeps a choice: it is no action");
        let e = registry::entry(id).unwrap_or_else(|| panic!("{id} is no entry"));
        assert_eq!(registry::claim(e.group, card, key), registry::Claim::Setting(id));
        assert_eq!(registry::search(&e.shown(e.title).to_lowercase(), &HERE).iter().any(|f| f.entry.id == id), HERE.lets(e.gate), "{id} is found by its name where available");
    }
    assert_eq!(registry::search("don't tell me again", &HERE).iter().any(|f| f.entry.id == "vrchat.perf-hint-mute"), orbiters_core::here::HERE.performance);
    assert_eq!(registry::search("agree orbiters", &HERE).iter().any(|f| f.entry.id == "translate.orbiters-agreement"), HERE.lets(registry::entry("translate.orbiters-agreement").unwrap().gate));
}

/// Batch 1208: the Footprint card's switches are Settings' own, not a second state: pressed there, they save the very values
/// Translation in VR's switch and the AI assistant's do (what the overlay and N4N0's ears follow to let their memory go).
#[test]
fn the_footprint_s_switches_save_settings_own_values() {
    let mut h = Harness::new();
    h.size = vec2(1280.0, 4000.0);
    let defaults = Settings::default();
    let mut rows = vec![("AI assistant", "/n4n0/assistant", defaults.n4n0.assistant)];
    if orbiters_core::here::HERE.reads() {
        rows.push(("Translation", "/translate/enabled", defaults.translate.enabled));
    }
    for (label, path, was) in rows {
        h.open("n4n0");
        h.recorder.patches.lock().unwrap().clear();
        let row = h.row(label);
        assert!(h.state.seen.iter().any(|(card, l, _)| *card == "Footprint" && l == label), "{label} is the Footprint card's");
        h.press(pos2(row.right() - 22.0, row.center().y));
        let value = h.patches().iter().find_map(|p| p.pointer(path).cloned());
        assert_eq!(value, Some(serde_json::Value::Bool(!was)), "{label}: {:?}", h.patches());
    }
}

/// Batch 1304: the three places N4N0 shows at are found by the search, each by what a person would call it, together at the top of their sub-tab, and
/// each switch saves the one setting there always was.
#[test]
fn where_n4n0_shows_is_found_and_each_switch_saves_its_own_setting() {
    if !(orbiters_core::here::HERE.around() && orbiters_core::here::HERE.steam_vr) {
        return;
    }
    for (words, id) in [("wheel", "vr.wheel"), ("action menu", "vr.wheel"), ("quick menu", "vr.quick-menu"), ("wrist", "vr.watch"), ("watch", "vr.watch"), ("left hand", "vr.wheel-left"), ("where n4n0 shows", "vr.wheel")] {
        assert!(registry::search(words, &HERE).iter().any(|f| f.entry.id == id), "{words} finds {id}");
    }
    let mut h = Harness::new();
    h.size = vec2(1280.0, 4000.0);
    for (label, path) in [
        (crate::where_shown::WHEEL, "/orbit/wheel"),
        ("On your left hand", "/orbit/wheel_left"),
        ("On your right hand", "/orbit/wheel_right"),
        (crate::where_shown::QUICK_MENU, "/orbit/quick_menu"),
        (crate::where_shown::WRIST, "/floating/watch"),
    ] {
        h.open("vr");
        assert_eq!(h.state.seen.iter().filter(|(_, l, _)| l == label).count(), 1, "{label} is there once");
        assert!(h.state.seen.iter().any(|(card, l, _)| *card == registry::CARD_WHERE && l == label), "{label}");
        h.recorder.patches.lock().unwrap().clear();
        let row = h.row(label);
        h.press(pos2(row.right() - 22.0, row.center().y));
        let patches = h.patches();
        let said: Vec<_> = patches.iter().filter_map(|p| p.pointer(path)).collect();
        assert_eq!(said, [&serde_json::Value::Bool(false)], "{label}: {patches:?}");
        assert!(patches.iter().all(|p| p.as_object().is_some_and(|sections| sections.len() == 1 && sections.values().all(|s| s.as_object().is_some_and(|s| s.len() == 1)))), "{label} alone: {patches:?}");
    }
}

/// Any control put inside a registered row needs its own entry: beside the row's own switch, in a row with only a button,
/// in a status row, a button that is no known action, or the row's own key a second time.
#[test]
fn another_control_inside_a_registered_row_needs_its_own_entry() {
    let mut missed = Vec::new();
    for (group, card, label, key, kind) in [
        ("voice", "N4N0's ears", "Wake word", "n4n0-wake-sensitivity", "slider"),
        ("voice", "N4N0's ears", "Wake word", "Keep listening", "button"),
        ("n4n0", "N4N0's menu", "Try it", "n4n0-menu-try-often", "toggle"),
        ("n4n0", "N4N0's menu", "Keyboard", "n4n0-menu-keyboard", "segments"),
        #[cfg(not(target_os = "macos"))]
        ("capture", "VRChat and OSC", "VRChat log", "log-keep", "toggle"),
        ("vr", "Around VRChat's menus", "Right now", "right-now-often", "toggle"),
        ("app", "About", "Updates", "update-channel", "segments"),
    ] {
        let mut h = Harness::new();
        h.open(group);
        let shown = h.state.group();
        assert!(h.unclaimed(shown).is_empty(), "{group}: {:?}", h.unclaimed(shown));
        let row = h.row(label);
        add_control(&mut h, card, key, kind, Rect::from_center_size(row.center(), vec2(48.0, 28.0)));
        if !h.unclaimed(shown).iter().any(|u| u.contains(key)) {
            missed.push(format!("{card} › {label}: {kind} {key:?}"));
        }
    }
    assert!(missed.is_empty(), "not caught:\n{}", missed.join("\n"));
}

/// Every key the registry names is drawn somewhere: an id salt or a button's label in the cards' own source (a key with a
/// slip of the pen would claim nothing, in a state these tests do not draw).
#[test]
fn every_key_the_registry_names_is_in_the_cards_source() {
    let sources = [
        include_str!("settings.rs"),
        include_str!("settings_n4n0.rs"),
        // The N4N0 tab's cards, in Settings since batch 1201 D.
        include_str!("n4n0.rs"),
        include_str!("avatar_gun.rs"),
        include_str!("settings_devices.rs"),
        include_str!("settings_device_projects.rs"),
        include_str!("settings_device_captures.rs"),
        include_str!("vrchat_link_card.rs"),
        // Account actions use the same labels in Settings and both popups.
        include_str!("../vrchat_link_ui.rs"),
        // The words of the Orbiters sign-in, the VRChat sign-in and linking (b1203).
        include_str!("sign_in_words.rs"),
        include_str!("vr_audio.rs"),
        include_str!("mic.rs"),
        include_str!("mic_grid.rs"),
        include_str!("settings_sounds.rs"),
        include_str!("form.rs"),
        include_str!("booster_card.rs"),
        include_str!("launch_card.rs"),
        include_str!("launcher/mac_vr.rs"),
        include_str!("translate_card.rs"),
        include_str!("language_card.rs"),
        include_str!("beta_feedback.rs"),
        include_str!("closing_row.rs"),
        include_str!("experimental.rs"),
        include_str!("experimental/integrated.rs"),
        include_str!("network.rs"),
        include_str!("perf_card.rs"),
        include_str!("appearance.rs"),
        include_str!("appearance_looks.rs"),
        // About's Uninstall row (batch 1203 A).
        include_str!("uninstall_offer.rs"),
        // Database backup (batch 1215).
        include_str!("db_backup_card.rs"),
        // The other VRChat tools (batch 1235).
        include_str!("other_tools_card.rs"),
        // Start's favourite headset and programs (batch 1216).
        include_str!("launcher/vr_start.rs"),
        // VRChat's sign-in, one form here and in place (batch 1260).
        include_str!("vrchat_sign_in.rs"),
        // The names of the logo's animations, on its button (batch 1261).
        include_str!("../../../orbiters-ui/src/n4n0_logo/duos.rs"),
    ]
    .concat();
    let named = ENTRIES.iter().flat_map(|e| e.controls.iter().copied()).chain(registry::ACTIONS.iter().map(|(_, k)| *k));
    let lost: Vec<&str> = named
        .filter(|key| match key.strip_suffix('*') {
            Some(start) => !sources.contains(&format!("\"{start}")),
            None => !sources.contains(&format!("\"{key}\"")),
        })
        .collect();
    assert!(lost.is_empty(), "{lost:?}");
}

/// Tests: a control as if drawn at `rect` in `card` (a second setting slipped into a row).
fn add_control(h: &mut Harness, card: &'static str, key: &str, kind: &'static str, rect: Rect) {
    h.state.seen_controls.push((card, key.to_owned(), rect));
    h.state.seen_kinds.push(kind);
}

/// Appearance: each choice is one press and saved at once, the keyboard presses as the pointer does, and one button puts
/// Orbiters' look back, whatever was chosen.
#[test]
fn appearance_is_chosen_in_one_press_and_put_back_in_one() {
    use orbiters_core::appearance::{AppearanceSettings, Background, Tint};
    orbiters_ui::widgets::watch_controls();
    let applied = |h: &mut Harness| {
        let patch = h.patches().last().cloned().expect("a change written");
        let (patched, left_out) = (*h.snap.settings).clone().patched(&patch);
        assert!(left_out.is_empty(), "{left_out:?}");
        *h.snap.settings = patched;
        h.settle_a_little();
    };
    let tile = |h: &Harness, key: &str, n: usize| h.state.seen_controls.iter().filter(|(_, k, _)| k == key).nth(n).map(|(_, _, r)| *r).unwrap_or_else(|| panic!("{key} {n}"));
    let mut h = Harness::new();
    h.size = vec2(1280.0, 4400.0);
    h.snap.settings.appearance = AppearanceSettings::default();
    h.open("appearance");
    let (_, on) = orbiters_ui::widgets::control(&h.ctx, "Reset").expect("Reset is drawn");
    assert!(!on, "Orbiters' look: nothing to reset");
    // A palette is a whole look.
    let at = tile(&h, "appearance-palette", 1);
    h.press(at.center());
    applied(&mut h);
    let a = h.snap.settings.appearance.clone();
    assert!(crate::appearance::PALETTES[1].is(&a), "{a:?}");
    // A tint of its own, an accent of its own.
    let at = tile(&h, "appearance-tint", 2);
    h.press(at.center());
    applied(&mut h);
    assert_eq!(h.snap.settings.appearance.tint, Tint::Slate);
    let at = tile(&h, "appearance-accent", 3);
    h.press(at.center());
    applied(&mut h);
    assert_eq!(h.snap.settings.appearance.accent, crate::appearance::ACCENTS[3]);
    // Any accent, along the strip.
    let strip = tile(&h, "appearance-hue", 0);
    h.press(strip.center());
    applied(&mut h);
    assert!(!crate::appearance::ACCENTS.contains(&h.snap.settings.appearance.accent));
    // A font, a background, then its colors and its motion.
    // (Nunito, the fourth, is Orbiters' own look since 2026-12-08: Montserrat, the fifth, is a change.)
    let at = tile(&h, "appearance-font", 4);
    h.press(at.center());
    applied(&mut h);
    assert_eq!(h.snap.settings.appearance.font, "montserrat");
    let at = tile(&h, "appearance-background", 1);
    h.press(at.center());
    applied(&mut h);
    assert_eq!(h.snap.settings.appearance.background, Background::AeroShards);
    let at = tile(&h, "appearance-background-colors", 5);
    h.press(at.center());
    applied(&mut h);
    assert_eq!(h.snap.settings.appearance.background_colors, orbiters_core::appearance::BackgroundColors::Daydream);
    let motion = tile(&h, "appearance-motion", 0);
    h.press(egui::pos2(motion.right() - 20.0, motion.center().y));
    applied(&mut h);
    let a = &h.snap.settings.appearance;
    assert!(a.animate && a.animate_while_playing);
    // Back, in one.
    let (r, on) = orbiters_ui::widgets::control(&h.ctx, "Reset").expect("Reset is drawn");
    assert!(on);
    h.press(r.center());
    applied(&mut h);
    assert!(h.snap.settings.appearance.is_orbiters(), "{:?}", h.snap.settings.appearance);
    // The keyboard: Tab reaches every choice, Enter chooses.
    let mut reached = false;
    for _ in 0..120 {
        h.key(egui::Key::Tab);
        let before = h.patches().len();
        let focused = h.ctx.memory(|m| m.focused());
        let on_palette = focused.and_then(|id| h.ctx.read_response(id)).is_some_and(|r| r.rect == tile(&h, "appearance-palette", 2));
        if on_palette {
            h.key(egui::Key::Enter);
            assert!(h.patches().len() > before, "Enter chose the palette the keyboard is on");
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab reaches the palettes");
}

/// Appearance at every width the window takes, in every language and in two of its fonts: no control past the page, none over its
/// row's words.
#[test]
fn appearance_fits_in_every_language_and_font() {
    let mut wrong = Vec::new();
    for font in ["", "roboto-slab"] {
        for language in Language::ALL {
            orbiters_ui::faces::in_face(font, || {
                in_language(language, || {
                    for width in [808.0, 1280.0] {
                        let mut h = Harness::new();
                        h.size = vec2(width, 820.0);
                        h.open("appearance");
                        for (label, control, text_w) in &h.state.seen_fields {
                            if *text_w < 120.0 && control.width() > 1.0 {
                                wrong.push(format!("{language:?} {font} {width}: {label:?} leaves its text {text_w:.0} pt"));
                            }
                        }
                        for (card, key, r) in &h.state.seen_controls {
                            if r.left() < 0.0 || r.right() > width - 24.0 {
                                wrong.push(format!("{language:?} {font} {width} › {card}: {key:?} goes past the page: {r:?}"));
                            }
                        }
                    }
                });
            });
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Batch 1129 J round 2: Settings says for which avatar the camera's tools are lined up and by whom, says (and only says) when Orbiters' own measure
/// keeps disagreeing with the person's lining up, and says when a lining up waits for the headset.
#[test]
fn the_camera_s_lining_up_says_for_which_avatar_and_by_whom() {
    use super::camera_line_up_words as words;
    use crate::camera_fits::{Disagreement, FitFrom, DISAGREEMENTS_SAID};
    assert!(words(Some("Velvet Fox"), Some(FitFrom::Person), None, false).contains("Velvet Fox"));
    assert!(words(Some("Velvet Fox"), Some(FitFrom::Person), None, false).starts_with("Lined up by you"));
    assert!(words(Some("Velvet Fox"), Some(FitFrom::Picture), None, false).starts_with("Measured by Orbiters"));
    assert!(words(Some("Velvet Fox"), None, None, false).starts_with("Not measured yet"));
    assert!(words(None, None, None, false).starts_with("VRChat has not said"));
    let often = Some(Disagreement { openings: DISAGREEMENTS_SAID, last_mm: 9.4 });
    assert!(words(Some("Velvet Fox"), Some(FitFrom::Person), often, false).contains("about 9 mm"), "said from the third opening");
    let once = Some(Disagreement { openings: 1, last_mm: 9.4 });
    assert!(!words(Some("Velvet Fox"), Some(FitFrom::Person), once, false).contains("mm"), "not for one opening");
    assert!(!words(Some("Velvet Fox"), Some(FitFrom::Picture), often, false).contains("mm"), "nothing to disagree with but the person's");
    assert!(words(Some("Velvet Fox"), Some(FitFrom::Picture), None, true).ends_with("show in VR."));
}

/// Round 2: in Settings › Overlay & VR, next to the other camera settings, "Line up in VR" asks the overlay for a lining up (through the fits' file,
/// which the overlay reads while the camera's tools show) and is greyed while it waits; Reset forgets the person's lining up of the avatar worn, and
/// is greyed where there is none.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_camera_s_line_up_and_reset_work_from_settings() {
    use crate::camera_fits::{Fit, FitFrom, Fits};
    orbiters_ui::widgets::watch_controls();
    let id = "avtr_settings_line_up_test";
    let mut fits = Fits::default();
    fits.keep(Some(id), Fit { by_person: true, ..Fit::HEADSET });
    fits.save();
    super::forget_camera_fits();
    let mut h = Harness::new();
    assert!(h.snap.settings.orbit.camera_tiles, "Around the camera is on by default");
    h.snap.n4n0.avatar_id = Some(id.into());
    h.snap.n4n0.states.avatar_id = Some(id.into());
    h.snap.n4n0.states.avatar_name = Some("Velvet Fox".into());
    h.open("vr.camera-line-up");
    h.row("Line up the camera tools");
    let (line_up, on) = orbiters_ui::widgets::control(&h.ctx, "Line up in VR").expect("Line up in VR is drawn");
    assert!(on);
    h.press(line_up.center());
    h.settle();
    assert!(Fits::load().line_up_asked, "asked of the overlay");
    assert!(!orbiters_ui::widgets::control(&h.ctx, "Line up in VR").unwrap().1, "greyed while it waits");
    let (reset, on) = orbiters_ui::widgets::control(&h.ctx, "Reset lining up").expect("Reset lining up is drawn");
    assert!(on, "the person lined this avatar up: it takes a press");
    h.press(reset.center());
    h.settle();
    assert_eq!(Fits::load().for_avatar(Some(id)).map(|(_, from)| from), None, "the person's lining up forgotten");
    assert!(Fits::load().line_up_asked, "and the ask kept");
    assert_ne!(Fits::load().for_avatar(Some(id)).map(|(_, from)| from), Some(FitFrom::Person));
    assert!(!orbiters_ui::widgets::control(&h.ctx, "Reset lining up").unwrap().1, "nothing left to reset: greyed");
}

/// b1203 (Enzo's friend: "Sign in to VRChat" led here, and the only button then opened the website): Settings › VRChat
/// account always shows, and says what stands in the way. Not signed in to Orbiters: the Orbiters sign-in, said as such
/// (pressed: the Orbiters sign-in, which opens the browser); Orbiters said no: said; not answered yet: asked; yes: the
/// VRChat form itself.
#[test]
fn the_vrchat_account_card_says_what_stands_in_the_way_and_never_hides() {
    use super::super::sign_in_words as words;
    orbiters_ui::widgets::watch_controls();
    let case = |account: AccountState, allowed: bool, refused: bool| {
        let mut h = Harness::new();
        h.snap.account.state = account;
        h.snap.vrchat_login.allowed = allowed;
        h.snap.vrchat_login.refused = refused;
        let texts = super::super::rest::texts(&h.open("account.vrchat"));
        (h, texts)
    };
    // The form's own control (its fields are not noted as controls).
    let form = |h: &Harness| orbiters_ui::widgets::control(&h.ctx, "Show the password").is_some();

    let (mut h, texts) = case(AccountState::SignedOut, false, false);
    assert!(texts.contains(orbiters_i18n::tr(words::ORBITERS_FIRST)), "{texts}");
    assert!(!form(&h), "no VRChat form without an Orbiters account");
    assert!(!texts.contains("Sign in to VRChat"), "nothing under VRChat's name leads to the browser");
    let (r, on) = orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr(words::SIGN_IN_ORBITERS)).expect("the Orbiters sign-in, by its name");
    assert!(on);
    h.press(r.center());
    assert_eq!(*h.recorder.sign_ins.lock().unwrap(), 1, "that press is the Orbiters sign-in, as it says");

    let (h, texts) = case(AccountState::SigningIn, false, false);
    assert!(texts.contains(orbiters_i18n::tr(words::FINISH_IN_BROWSER)), "{texts}");
    assert!(!form(&h));

    let (h, texts) = case(AccountState::SignedIn { username: "TestMember".into() }, false, true);
    assert!(texts.contains(orbiters_i18n::tr(words::NOT_OPEN_WHY)), "{texts}");
    assert!(!form(&h) && *h.recorder.sign_ins.lock().unwrap() == 0);

    let (h, texts) = case(AccountState::SignedIn { username: "TestMember".into() }, false, false);
    assert!(texts.contains(orbiters_i18n::tr(words::CHECKING)), "not answered yet: asked, never a no: {texts}");
    assert!(!form(&h));

    let (h, _) = case(AccountState::SignedIn { username: "TestMember".into() }, true, false);
    assert!(form(&h), "allowed: the VRChat form, in this app");
}

/// b1203: the linked accounts' card never stays on "Reading your linked accounts…" once a read failed: each outcome has
/// its own line, and Try again where pressing can help (not reached, refused).
#[test]
fn the_linked_accounts_card_says_why_it_has_no_list() {
    use crate::pages::vrchat_link_card as card;
    use crate::parts::vrchat_link::Unread;
    orbiters_ui::widgets::watch_controls();
    let case = |unread: Option<Unread>| {
        let mut h = Harness::new();
        h.snap.vrchat_link = crate::parts::vrchat_link::Status { read: false, unread, ..Default::default() };
        let texts = super::super::rest::texts(&h.open("account.vrchat-links"));
        (h, texts)
    };
    let try_again = |h: &Harness| orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr(card::TRY_AGAIN));
    let (h, texts) = case(None);
    assert!(texts.contains(orbiters_i18n::tr(card::LOADING)) && try_again(&h).is_none(), "the first read under way: {texts}");
    for (unread, retry) in [
        (Unread::NotOffered, false),
        (Unread::Refused { message: "Made-up refusal".into() }, true),
        (Unread::Unreachable, true),
    ] {
        let (mut h, texts) = case(Some(unread.clone()));
        assert!(texts.contains(&card::unread_line(&unread)), "{unread:?}: {texts}");
        assert!(!texts.contains(orbiters_i18n::tr(card::LOADING)), "{unread:?}: no Reading… left");
        assert_eq!(try_again(&h).is_some(), retry, "{unread:?}");
        if let Some((r, _)) = try_again(&h) {
            h.press(r.center());
            assert_eq!(h.recorder.links.lock().unwrap().last(), Some(&crate::parts::vrchat_link::Ask::Refresh));
        }
    }
}

/// Batch 1220 item 1: clicking "Restart to update" or "Look now" in Settings transitions immediately on the
/// click frame before any service snapshot arrives, and rolls back cleanly on failure.
#[test]
fn settings_update_buttons_give_immediate_feedback_and_roll_back_on_error() {
    use crate::ipc::UpdateAction;
    use crate::state::UpdateState;
    orbiters_ui::widgets::watch_controls();

    let mut h = Harness::new();
    h.snap.update.enabled = true;
    h.snap.update.channel = orbiters_update::channels::NIGHTLY.into();
    h.snap.update.state = UpdateState::Ready { version: "0.3.16".into(), notes: String::new(), older: false, blocked: false };
    let _ = h.open("app.updates");

    let (btn_rect, enabled) = orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr("Restart to update")).expect("Restart to update button visible");
    assert!(enabled);
    h.press(btn_rect.center());
    assert_eq!(h.recorder.updates.lock().unwrap().last(), Some(&UpdateAction::Restart { now: false }));

    // Next frame with unchanged snapshot: already shows "Starting update…" and no clickable Restart button!
    let texts = super::super::rest::texts(&h.frame(vec![]));
    assert!(texts.contains(orbiters_i18n::tr("Starting update…")), "immediate feedback before service reply: {texts}");
    assert!(orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr("Restart to update")).is_none());

    // Service reports Windows blocked setup -> rolls back cleanly and re-enables "Restart to update".
    h.snap.update.state = UpdateState::Ready { version: "0.3.16".into(), notes: String::new(), older: false, blocked: true };
    let texts = super::super::rest::texts(&h.frame(vec![]));
    assert!(!texts.contains(orbiters_i18n::tr("Starting update…")), "rolled back cleanly: {texts}");
    assert!(orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr("Restart to update")).is_some());

    // A Mac's app on its disk image: what to do instead, and no restart that must fail (production 60285).
    h.snap.update.to_move = true;
    let texts = super::super::rest::texts(&h.frame(vec![]));
    assert!(texts.contains("Applications") && orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr("Restart to update")).is_none(), "{texts}");
    h.snap.update.to_move = false;

    // "Look now" also gives immediate "Checking…" feedback before service replies.
    h.snap.update.state = UpdateState::Idle;
    let _ = h.frame(vec![]);
    let (look_rect, enabled) = orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr("Look now")).expect("Look now visible");
    assert!(enabled);
    h.press(look_rect.center());
    assert_eq!(h.recorder.updates.lock().unwrap().last(), Some(&UpdateAction::Check));
    let texts = super::super::rest::texts(&h.frame(vec![]));
    assert!(texts.contains(orbiters_i18n::tr("Checking…")), "immediate checking feedback: {texts}");
}

/// Home says that an account was linked, with no report button, and nothing of one another Orbiters account holds (the owner, 2026-12-31);
/// Settings requires a second confirmation click ("Send report" + "Cancel") before sending `Ask::Report`.
#[test]
fn vrchat_link_home_linked_hides_report_and_settings_requires_confirmation() {
    use crate::pages::vrchat_link_card as card;
    use crate::parts::vrchat_link::{Ask, Linked, Said, Status};
    orbiters_ui::widgets::watch_controls();

    // 1. Home card: Said::Linked has no Report button; Said::Elsewhere has no card.
    let render_home_card = |said: Said| -> (String, Option<Rect>, Vec<Ask>) {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        orbiters_ui::anim::set_live(&ctx, false);
        let recorder = Arc::new(Recorder::default());
        let ctl: Ctl = recorder.clone();
        let mut snap = Snapshot::new(Settings::default());
        snap.vrchat_link = Status { about: Some("usr_nova".into()), said: Some(said), ..Default::default() };
        let mut toasts = Toasts::default();
        let mut out = egui::FullOutput::default();
        for t in [1.0, 2.0] {
            let input = RawInput { screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(720.0, 240.0))), time: Some(t), ..Default::default() };
            out = ctx.run_ui(input, |ui| {
                let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                card::card(ui, &mut cx, 0);
            });
            out.textures_delta.clear();
        }
        let texts = super::super::rest::texts(&out);
        let btn = orbiters_ui::widgets::control(&ctx, orbiters_i18n::tr(card::REPORT)).map(|(r, _)| r);
        let asks = recorder.links.lock().unwrap().clone();
        (texts, btn, asks)
    };
    let (linked_texts, linked_btn, _) = render_home_card(Said::Linked { name: "Nova".into(), proven: false });
    assert!(linked_texts.contains("Nova"), "{linked_texts}");
    assert!(linked_btn.is_none(), "happy Linked Home card must not show a Report button");

    let (elsewhere_texts, elsewhere_btn, _) = render_home_card(Said::Elsewhere { name: "Nova".into() });
    assert!(!elsewhere_texts.contains("Nova"), "Home says nothing of a link held elsewhere: {elsewhere_texts}");
    assert!(elsewhere_btn.is_none(), "its report is in Settings");

    // 2. Settings card: 1st click on the row report icon arms confirmation (no Ask::Report sent);
    // Cancel disarms; re-arming + clicking "Send report" sends Ask::Report once.
    let mut h = Harness::new();
    h.snap.vrchat_link = Status {
        read: true,
        accounts: vec![Linked { vrchat_id: "usr_nova".into(), display_name: "Nova".into(), primary: true, how: "app".into(), image_url: String::new(), proven: false }],
        ..Default::default()
    };
    let _ = h.open("account.vrchat-links");
    let (report_rect, enabled) = orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr(card::REPORT)).expect("row report icon button");
    assert!(enabled);
    h.press(report_rect.center());
    assert!(h.recorder.links.lock().unwrap().is_empty(), "first click must only arm confirmation, never send Ask::Report");

    let texts = super::super::rest::texts(&h.frame(vec![]));
    assert!(texts.contains(orbiters_i18n::tr(card::REPORT_SURE)), "armed row shows Send report: {texts}");
    assert!(texts.contains(orbiters_i18n::tr("Cancel")), "armed row shows Cancel: {texts}");

    // Clicking Cancel disarms without sending Ask::Report.
    let (cancel_rect, _) = orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr("Cancel")).expect("Cancel button");
    h.press(cancel_rect.center());
    assert!(h.recorder.links.lock().unwrap().is_empty(), "Cancel must not send Ask::Report");
    let texts = super::super::rest::texts(&h.frame(vec![]));
    assert!(!texts.contains(orbiters_i18n::tr(card::REPORT_SURE)), "Cancel disarms row: {texts}");

    // Re-arm and confirm with "Send report".
    let (report_rect, _) = orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr(card::REPORT)).expect("row report icon button again");
    h.press(report_rect.center());
    let _ = h.frame(vec![]);
    let (sure_rect, _) = orbiters_ui::widgets::control(&h.ctx, orbiters_i18n::tr(card::REPORT_SURE)).expect("Send report button");
    h.press(sure_rect.center());
    assert_eq!(h.recorder.links.lock().unwrap().as_slice(), &[Ask::Report { vrchat_id: "usr_nova".into() }]);
}


/// Batch 1235: the other tools' card is there only with a tool, each switch is its own, and a backup is put back by a second press, never
/// while the tool is open, and with its switch turned off.
#[test]
fn another_tools_database_is_written_only_when_asked_and_put_back_only_when_sure() {
    use crate::parts::other_tools::{Ask, Restored, Standing, Tool, Which};
    orbiters_ui::widgets::watch_controls();
    let asked = |h: &Harness| h.recorder.other_tools.lock().unwrap().iter().filter(|a| **a != Ask::Look).copied().collect::<Vec<_>>();
    let spot = |h: &Harness, key: &str| h.state.seen_controls.iter().find(|(_, k, _)| k == key).map(|(_, _, r)| r.center()).unwrap_or_else(|| panic!("{key}"));
    let mut h = Harness::new();
    h.size = vec2(1280.0, 3600.0);
    h.snap.other_tools.rows.truncate(1);
    h.open("capture");
    assert_eq!(*h.recorder.other_tools.lock().unwrap(), [Ask::Look], "looked for once a visit");
    assert!(!h.snap.settings.other_tools.any(), "off until turned on");
    let at = spot(&h, "other-tools-vrcx");
    h.press(at);
    let patch = h.patches().last().cloned().expect("a change written");
    let (patched, left_out) = (*h.snap.settings).clone().patched(&patch);
    assert!(left_out.is_empty() && patched.other_tools.vrcx && patched.other_tools.vrcx_since > 0 && !patched.other_tools.vrcx0 && !patched.other_tools.vrcnext);
    *h.snap.settings = patched;
    // Open: nothing to press.
    h.snap.other_tools.rows[0].standing = Standing::Open;
    h.settle_a_little();
    assert!(!orbiters_ui::widgets::control(&h.ctx, "Restore").expect("Restore is drawn").1);
    h.snap.other_tools.rows[0].standing = Standing::UpToDate;
    h.settle_a_little();
    let at = orbiters_ui::widgets::control(&h.ctx, "Restore").unwrap().0.center();
    h.press(at);
    assert!(asked(&h).is_empty(), "the first press only asks");
    let at = orbiters_ui::widgets::control(&h.ctx, "Restore").unwrap().0.center();
    h.press(at);
    assert_eq!(asked(&h), [Ask::Restore(Tool::Vrcx, Which::First)]);
    let patch = h.patches().last().cloned().unwrap();
    assert!(!(*h.snap.settings).clone().patched(&patch).0.other_tools.vrcx, "and its switch is off, for the page's own next change too");
    // A copy of a later day too: each has its own button, and says which it is.
    h.recorder.other_tools.lock().unwrap().clear();
    h.snap.other_tools.rows[0].newest = Some(86_400 * 3);
    h.settle_a_little();
    let at = orbiters_ui::widgets::control(&h.ctx, "Restore").unwrap().0.center();
    h.press(at);
    h.settle_a_little();
    let at = orbiters_ui::widgets::control(&h.ctx, "The newest one").expect("the newest").0.center();
    assert!(orbiters_ui::widgets::control(&h.ctx, "Before N4N0").expect("the first").1);
    h.press(at);
    assert_eq!(asked(&h), [Ask::Restore(Tool::Vrcx, Which::Newest)]);
    h.snap.other_tools.rows[0].restored = Some(Restored::Done);
    h.settle_a_little();
    // No tool here (a Mac without them): no switch, and the card still takes a file.
    h.snap.other_tools.rows.clear();
    h.settle_a_little();
    assert!(!h.state.seen_controls.iter().any(|(_, k, _)| k.starts_with("other-tools-vrc")));
    assert!(orbiters_ui::widgets::control(&h.ctx, "Choose a file").is_some());
}

/// Batch 1236: a tool that is only imported has a button while its database is here, none while it is being imported or when nothing of it can be
/// had; a file is taken only for an account, and not a second one meanwhile; what came from a tool is taken out at the second press.
#[test]
fn the_smaller_tools_are_imported_when_asked() {
    use crate::parts::db_import::{Ask, CameFrom, Card, CardState, FileState, Imported, No, Once, Removing, Tool};
    orbiters_ui::widgets::watch_controls();
    let button = |h: &Harness, label: &str| orbiters_ui::widgets::control(&h.ctx, label);
    let press = |h: &mut Harness, label: &str| {
        let at = orbiters_ui::widgets::control(&h.ctx, label).unwrap_or_else(|| panic!("no {label}")).0.center();
        h.press(at);
        h.recorder.db_import.lock().unwrap().last().cloned()
    };
    let came = CameFrom { visits: 3, people: 2, videos: 0, any: true };
    let mut h = Harness::new();
    h.size = vec2(1280.0, 6000.0);
    h.snap.other_tools.rows.clear();
    h.snap.db_import.once = vec![Once { here: true, imported: Some(Imported { at: 5, visits: 3, ..Imported::default() }), came, ..Once::of(Tool::Timeline) }];
    h.snap.launcher.source = orbiters_core::launcher::Source::Nothing;
    h.open("capture");
    assert!(h.recorder.db_import.lock().unwrap().is_empty(), "for nobody nothing is looked for");
    assert!(button(&h, "Import again").is_none(), "nobody's history to put it in");
    assert!(!button(&h, "Choose a file").expect("the file row").1);
    h.snap.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: "usr_me".into(), name: "Me".into() };
    h.settle_a_little();
    assert!(button(&h, "Choose a file").unwrap().1);
    assert_eq!(*h.recorder.db_import.lock().unwrap(), [Ask::Look], "once for each account and visit");
    assert_eq!(press(&mut h, "Import again"), Some(Ask::Import { tool: Tool::Timeline, account: "usr_me".into() }));
    // Another account came on show and its look is not done: the rows are still the first one's, and none can be pressed for this one.
    h.snap.db_import.cards = vec![Card { tool: Tool::Timeline, state: CardState::Failed { why: crate::parts::db_import::Why::Store } }];
    assert_eq!(crate::pages::db_import_card::of(&h.snap).len(), 1);
    h.snap.db_import.whose = "usr_before".into();
    assert!(crate::pages::db_import_card::of(&h.snap).is_empty(), "nor on Home");
    h.snap.db_import.cards.clear();
    h.settle_a_little();
    assert!(button(&h, "Remove").is_none() && button(&h, "Import again").is_none());
    h.snap.db_import.whose = "usr_me".into();
    h.settle_a_little();
    // Taken out at the second press, never at the first, and not after a "Cancel".
    let removed = |h: &Harness| h.recorder.db_import.lock().unwrap().iter().filter(|a| matches!(a, Ask::Remove { .. })).count();
    press(&mut h, "Remove");
    h.settle_a_little();
    press(&mut h, "Cancel");
    h.settle_a_little();
    assert!(button(&h, "Import again").is_some() && removed(&h) == 0);
    press(&mut h, "Remove");
    h.settle_a_little();
    assert_eq!(press(&mut h, "Remove"), Some(Ask::Remove { tool: Tool::Timeline, account: "usr_me".into() }));
    h.snap.db_import.once[0].removing = Some(Removing::Running);
    h.settle_a_little();
    assert!(button(&h, "Remove").is_none() && button(&h, "Import again").is_none() && removed(&h) == 1);
    h.snap.db_import.once[0].removing = None;
    h.snap.db_import.cards = vec![Card { tool: Tool::Timeline, state: CardState::Importing { done: 1, total: 9 } }];
    h.snap.db_import.file = Some(FileState::Reading { done: 0, total: 0 });
    h.settle_a_little();
    assert!(button(&h, "Import again").is_none() && button(&h, "Remove").is_none() && !button(&h, "Choose a file").unwrap().1);
    h.snap.db_import.cards.clear();
    h.snap.db_import.once = vec![Once { here: true, refused: Some(No::OtherAccount), ..Once::of(Tool::Albums) }];
    h.settle_a_little();
    assert!(button(&h, "Import").is_none() && button(&h, "Import again").is_none() && button(&h, "Remove").is_none());
    // Neither the tool's own database nor a picked file says whose it is: each is asked about, for the account on show only.
    h.snap.db_import.once = vec![Once { here: true, asks: Some("a".into()), ..Once::of(Tool::PhotoN) }];
    h.snap.db_import.file = None;
    h.settle_a_little();
    let mine = |tool, id: &str, picked, yes| Some(Ask::Mine { tool, id: id.into(), account: "usr_me".into(), picked, yes });
    assert_eq!(press(&mut h, "Yes, add it"), mine(Tool::PhotoN, "a", false, true));
    h.snap.db_import.once.clear();
    h.snap.db_import.file = Some(FileState::Whose { tool: Tool::Vrcaa, id: "b".into(), account: "usr_me".into() });
    h.settle_a_little();
    assert!(button(&h, "Choose a file").is_none());
    assert_eq!(press(&mut h, "Yes, add it"), mine(Tool::Vrcaa, "b", true, true));
    assert_eq!(press(&mut h, "Cancel"), mine(Tool::Vrcaa, "b", true, false));
    h.snap.db_import.file = Some(FileState::Whose { tool: Tool::Vrcaa, id: "b".into(), account: "usr_before".into() });
    h.settle_a_little();
    assert!(button(&h, "Yes, add it").is_none() && button(&h, "Choose a file").is_some(), "asked of another account");
}

/// The sign-in window (batch 1260) alone over an empty page, frame by frame.
fn sign_in_frame(h: &mut Harness, window: &mut crate::pages::vrchat_sign_in::Window, events: Vec<Event>) -> String {
    h.time += 1.0 / 60.0;
    let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)), time: Some(h.time), events, ..Default::default() };
    let mut out = h.ctx.run_ui(input, |ui| window.show(ui.ctx(), &h.ctl, &h.snap));
    out.textures_delta.clear();
    super::super::rest::texts(&out)
}

fn sign_in_settled(h: &mut Harness, window: &mut crate::pages::vrchat_sign_in::Window) -> String {
    let mut texts = String::new();
    for _ in 0..60 {
        texts = sign_in_frame(h, window, Vec::new());
    }
    texts
}

fn tap(h: &mut Harness, window: &mut crate::pages::vrchat_sign_in::Window, key: egui::Key) {
    for pressed in [true, false] {
        sign_in_frame(h, window, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
    }
}

/// "Sign in" grows into the form where it was pressed: the made-up name and password are typed and sent from the keyboard alone, the
/// password is gone from the form at once, the second step is asked in the same window, and it closes by itself once signed in.
#[test]
fn signing_in_to_vrchat_happens_where_sign_in_was_pressed() {
    use crate::controller::vrchat_login::Command;
    use crate::pages::vrchat_sign_in::{Press, Window};
    in_language(Language::En, || {
        let mut h = Harness::new();
        let mut window = Window::default();
        let button = Rect::from_min_size(pos2(1100.0, 120.0), vec2(90.0, 28.0));
        assert_eq!(window.pressed(&h.snap, button), Press::Here);
        let texts = sign_in_settled(&mut h, &mut window);
        for said in ["VRChat account", "Sign in with a QR code", "Username", "Password", "Sign in to VRChat"] {
            assert!(texts.contains(said), "{said}: {texts}");
        }
        assert!(!texts.contains("VRCX"), "VRCX is not here: {texts}");
        // The name's field has the keys already.
        sign_in_frame(&mut h, &mut window, vec![Event::Text("DesktopTester".into())]);
        tap(&mut h, &mut window, egui::Key::Tab);
        let texts = sign_in_frame(&mut h, &mut window, vec![Event::Text("made-up-only".into())]);
        assert!(window.holds_a_secret());
        assert!(!texts.contains("made-up-only"), "a password shows as dots");
        tap(&mut h, &mut window, egui::Key::Enter);
        let sent = h.recorder.vrchat.lock().unwrap().clone();
        assert!(matches!(&sent[..], [Command::SignIn { username, password }] if username == "DesktopTester" && password.0 == "made-up-only"), "{sent:?}");
        assert!(!format!("{sent:?}").contains("made-up-only"), "never in a log");
        assert!(!window.holds_a_secret(), "gone from the form once sent");

        // VRChat asks for the second step: the same window, its field with the keys; a press beside it loses nothing.
        h.snap.vrchat_login.methods = vec![orbiters_core::vrchat_api::TwoFactor::Totp];
        assert!(sign_in_settled(&mut h, &mut window).contains("The six digits your authenticator app shows"));
        let beside = pos2(60.0, 700.0);
        for pressed in [true, false] {
            sign_in_frame(&mut h, &mut window, vec![Event::PointerMoved(beside), Event::PointerButton { pos: beside, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        assert!(sign_in_settled(&mut h, &mut window).contains("The six digits your authenticator app shows"), "still there");

        // Signed in: it goes by itself, and "Sign in" pressed now leads to the account in Settings.
        h.snap.vrchat_login.methods.clear();
        h.snap.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: "usr_a".into(), display_name: "Sample".into(), ..Default::default() });
        assert!(!sign_in_settled(&mut h, &mut window).contains("VRChat account"), "closed by itself");
        assert_eq!(window.pressed(&h.snap, button), Press::Settings);
    });
}

/// VRCX's own sign-in is offered in the window where VRCX is, and taken only at its press; closing the window forgets the password.
#[test]
fn the_sign_in_window_offers_vrcx_and_forgets_as_it_closes() {
    use crate::controller::vrchat_login::Command;
    in_language(Language::En, || {
        let mut h = Harness::new();
        h.snap.launcher.source = orbiters_core::launcher::Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 1, following: false, account: String::new() };
        let mut window = crate::pages::vrchat_sign_in::Window::default();
        window.pressed(&h.snap, Rect::from_min_size(pos2(200.0, 120.0), vec2(90.0, 28.0)));
        widgets::watch_controls();
        assert!(sign_in_settled(&mut h, &mut window).contains("Your VRCX sign-in"));
        assert!(h.recorder.vrchat.lock().unwrap().is_empty(), "nothing is taken before its press");
        let at = widgets::control(&h.ctx, "Use my VRCX sign-in").expect("its button").0.center();
        for pressed in [true, false] {
            sign_in_frame(&mut h, &mut window, vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        assert!(matches!(&h.recorder.vrchat.lock().unwrap()[..], [Command::UseVrcx]));
        window.stand_in_typed();
        assert!(window.holds_a_secret());
        tap(&mut h, &mut window, egui::Key::Escape);
        assert!(!window.holds_a_secret(), "closed: the password is gone");
        assert!(!sign_in_settled(&mut h, &mut window).contains("VRChat account"));
    });
}
