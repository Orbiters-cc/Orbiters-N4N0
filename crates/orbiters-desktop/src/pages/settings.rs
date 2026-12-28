//! Settings page (REQUEST21 2): every setting of the app, in sub-tabs (a side list, a row of tabs in a narrow window) with
//! a search over all of them, as the Orbiters website's admin page has them. Each setting is in the registry
//! ([`super::settings_registry`]) once: the search lists it with its sub-tab and card, a result or a link from elsewhere
//! (`State::open`) opens its sub-tab, scrolls it into view and lights it briefly. Changes apply as they are made (shown
//! at once, saved in the background); text fields apply with their Save button (see [`super::form`]).

use orbiters_core::app_log::OrLog as _;
#[cfg(target_os = "macos")]
use orbiters_core::locks::*;
use super::form::{self, Texts};
use super::mic::{mic_test, MicTest};
use super::settings_registry::{self as registry, Entry, Found, Group, Open};
use super::{section, Cx, Job};
use crate::backend::Ctl;
use crate::ipc::UpdateAction;
use crate::state::{AccountState, Snapshot, UpdateState};
use egui::{pos2, vec2, Align2, Id, Layout, Rect, Sense, Ui, UiBuilder};
use orbiters_core::settings::{CoverageOverlay, RigViews, Settings, ViewGpu, WhilePlaying, WindowGpu};
use orbiters_i18n::{fill, mark, tr, tr_ctx, tr_n};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Variant};
use orbiters_ui::{format, icons, toast};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Folder {
    Sessions,
    Raw,
    Videos,
}

#[derive(Default)]
pub struct State {
    /// About's "Uninstall Orbiters - N4N0…" dialog, while it is open (batch 1203 A).
    uninstall: Option<super::uninstall_offer::Offer>,
    vrchat: VrchatForm,
    /// The Spout sender, the record parameter and N4N0's AFK message as typed, until saved.
    texts: Texts,
    log_open: bool,
    picker: Option<(Folder, Job<Option<PathBuf>>)>,
    /// The database backup card (batch 1215).
    db_backup: super::db_backup_card::State,
    /// The other VRChat tools kept up to date (batch 1235).
    other_tools: super::other_tools_card::State,
    mic: MicTest,
    /// The microphone N4N0 listens to, tested.
    ears_mic: MicTest,
    mic_grid: super::mic_grid::State,
    /// "Sign out" was pressed once: it asks before signing every tool out.
    confirm_sign_out: bool,
    /// The linked VRChat account whose Unlink or Report waits for its second press (b1203 / b1220).
    vrchat_link_confirm: Option<super::vrchat_link_card::Confirm>,
    /// My devices: the name as typed, what asks before it is done.
    devices: super::settings_devices::DevicesUi,
    /// Whether Windows starts the app: read when the page opens (on the visit it was read), set at once by its switch
    /// while the registry is written.
    windows_start: Option<bool>,
    windows_read: u64,
    windows_job: Option<Job<Result<(), String>>>,
    /// The start with SteamVR as switched, until the settings say so, and SteamVR being told meanwhile.
    steamvr_shown: Option<bool>,
    steamvr_job: Option<(bool, Job<Result<bool, String>>)>,
    /// "When SteamVR starts": Windows' sound devices in VR.
    vr_audio: super::vr_audio::State,
    /// VRChat on the network, where it does not run on this computer.
    network: super::network::State,
    /// Experimental: the add-on.
    experimental: super::experimental::State,
    /// The FPS booster's card.
    booster: super::booster_card::State,
    /// Appearance: what its card of fonts read, and what is typed there.
    appearance: super::appearance::State,
    /// How menus close in a headset: its small pictures (batch 1235).
    closing: super::closing_row::State,
    /// Beta feedback: the menu mismatch buttons and their reports.
    beta: super::beta_feedback::State,
    /// The N4N0 tab's cards, here since the tab became Social (batch 1201 D): the avatar gun's picker.
    n4n0: super::n4n0::State,
    /// The sub-tab shown: kept while the app runs, whatever page is visited in between.
    group: Group,
    /// When it was chosen (its cards enter from then), and how many times one was.
    group_since: f64,
    group_visits: u64,
    /// The sub-tab drawn last frame: another one starts at its top.
    drawn: Option<Group>,
    /// What is typed in the search.
    query: String,
    /// The search as it was last frame (a new one starts at the top of its results).
    searched: Option<String>,
    /// The result the arrow keys are on, and how many results show.
    active: usize,
    limit: usize,
    /// The search field, to know when it has the keys.
    search_id: Option<Id>,
    /// A setting to bring into view and light, once its sub-tab draws it.
    jump: Option<Jump>,
    /// The setting the search opened, said above its sub-tab until dismissed.
    found: Option<&'static str>,
    /// How many of the notices the log shows.
    log_shown: usize,
    /// What the search finds, for the text, the language and what can show here it was looked for with.
    results: Option<((String, orbiters_i18n::Language, registry::Open), Vec<registry::Found>)>,
    /// Cached sidebar width for `(language, group count, ppp_bits)` to avoid re-measuring all sub-tab labels every frame.
    side_w_cache: Option<((orbiters_i18n::Language, usize, u32), f32)>,
    /// Cached visible groups for the current `registry::Open` gates (avoids per-frame `Vec<Group>` allocation).
    groups_cache: Option<(registry::Open, Vec<Group>)>,
    /// Cached working `Settings` draft paired with its source `Arc<Settings>` to avoid cloning all `Settings` heap fields
    /// on pure scroll/static frames. Always invalidated on interactive pointer/keyboard events or when `asked.apply` fires.
    draft_cache: Option<(std::sync::Arc<Settings>, Settings)>,
    /// Tests: the rows drawn last frame (their card's English title, their label, where), and the cards.
    /// The arrows moved the lit result this frame: it is brought into view.
    keyed: bool,
    /// How many of the worker log's last lines show (older ones a press of Show more away).
    worker_shown: usize,
    #[cfg(test)]
    pub(super) seen: Vec<(&'static str, String, Rect)>,
    #[cfg(test)]
    pub(super) seen_cards: Vec<(&'static str, Rect)>,
    /// Tests: the controls drawn last frame (their card's English title, their key, where).
    #[cfg(test)]
    pub(super) seen_controls: Vec<(&'static str, String, Rect)>,
    /// Tests: the kind of each of those controls (toggle, slider, button…), in the same order.
    #[cfg(test)]
    pub(super) seen_kinds: Vec<&'static str>,
    /// Tests: each row drawn last frame: its label, the room it gave its control, the width left to its text.
    #[cfg(test)]
    pub(super) seen_fields: Vec<(String, Rect, f32)>,
    /// Tests: where each result was drawn last frame.
    #[cfg(test)]
    pub(super) result_rects: Vec<Rect>,
}

/// A setting being brought into view: when it was lit, and the frames it was waited for.
#[derive(Clone, Copy, Debug)]
struct Jump {
    id: &'static str,
    lit: Option<f64>,
    waited: u32,
    /// Brought into view without being lit (screenshots of older scenes).
    quiet: bool,
}

impl State {
    /// Ends the mic test (leaving the page).
    /// The N4N0 tab's cards shown here (batch 1201 D): the avatar gun's picker.
    pub fn n4n0_mut(&mut self) -> &mut super::n4n0::State {
        &mut self.n4n0
    }

    /// Whether the active Settings sub-tab renders process resources or machine footprint (`n4n0.resources` / `footprint`).
    pub fn shows_resources(&self) -> bool {
        matches!(self.group, Group::N4n0 | Group::Language)
    }

    /// Whether Settings is currently on the Appearance sub-tab (which paints the 9 background scene preview tiles).
    pub fn in_appearance(&self) -> bool {
        self.group == Group::Appearance
    }

    /// Whether Settings (Appearance specimens/tiles or N4N0 avatar gun) holds decoded textures safe to shed.
    pub fn has_unseen_cache(&self) -> bool {
        self.appearance.has_unseen_cache() || self.n4n0.has_unseen_cache()
    }

    /// Releases decoded textures held by Settings sub-tabs when leaving Settings or backgrounding.
    pub fn let_go_of_unseen_cache(&mut self) -> bool {
        let mut shed = false;
        shed |= self.appearance.release_pictures();
        shed |= self.n4n0.release_pictures();
        shed
    }

    pub fn stop_mic_test(&mut self) {
        self.mic = MicTest::default();
        self.ears_mic = MicTest::default();
        self.mic_grid.stop();
        self.vr_audio.stop();
        self.vrchat.password.clear();
        self.vrchat.code.clear();
    }

    /// Opens Settings on `target`: a setting's id (`account.vrchat`, its sub-tab shows, it comes into view and is lit) or
    /// a sub-tab's (`vr`). Whatever was searched gives way. False when there is no such setting or sub-tab.
    pub fn open(&mut self, target: &str, now: f64) -> bool {
        let (group, jump) = match (registry::entry(target), Group::of_id(target)) {
            (Some(entry), _) => (entry.group, Some(entry.id)),
            (None, Some(group)) => (group, None),
            (None, None) => return false,
        };
        self.choose_group(group, now);
        self.jump = jump.map(|id| Jump { id, lit: None, waited: 0, quiet: false });
        true
    }

    /// Screenshots: Appearance, with this computer's fonts shown as a list of these.
    pub(crate) fn stage_fonts(&mut self, names: &[&str]) {
        self.appearance.stage_fonts(names);
    }

    /// The sub-tab shown (tests, screenshots).
    pub fn group(&self) -> Group {
        self.group
    }

    fn choose_group(&mut self, group: Group, now: f64) {
        if group != self.group || !self.query.is_empty() {
            self.group_since = now;
            self.group_visits += 1;
        }
        self.group = group;
        self.query.clear();
        self.found = None;
        self.jump = None;
    }

    /// Screenshots: something typed in the search.
    pub(crate) fn stage_search(&mut self, query: &str) {
        self.query = query.to_owned();
    }

    /// Screenshots: the setting `id` as the search opened it (said above its sub-tab).
    pub(crate) fn stage_found(&mut self, id: &str) {
        self.found = registry::entry(id).map(|e| e.id);
    }

    /// Show the device removal confirmation with a stand-in member.
    pub(crate) fn stage_device_removal(&mut self, device: &str) {
        self.devices.confirm_remove = Some(device.to_owned());
    }

    /// Screenshots: arm Unlink or Report confirmation on the Linked VRChat accounts card.
    pub(crate) fn stage_vrchat_link_confirm(&mut self, confirm: Option<super::vrchat_link_card::Confirm>) {
        self.vrchat_link_confirm = confirm;
    }

    /// Screenshots: a tool's "Restore" pressed once.
    pub(crate) fn stand_in_restore(&mut self, tool: crate::parts::other_tools::Tool) {
        self.other_tools.confirm = Some(tool);
    }

    /// Screenshots: "Remove" of what came from a smaller tool pressed once.
    pub(crate) fn stand_in_remove(&mut self, tool: crate::parts::db_import::Tool) {
        self.other_tools.remove = Some(tool);
    }

    /// Screenshots of the scenes made before the sub-tabs: the setting they show comes into view, unlit.
    pub(crate) fn quietly(&mut self) {
        if let Some(jump) = self.jump.as_mut() {
            jump.quiet = true;
        }
    }
}

/// What a sub-tab's cards asked of the page while they were drawn.
#[derive(Default)]
struct Asked {
    apply: bool,
    free_space: bool,
    want_log: bool,
    quit: bool,
    /// The page that tells the Orbiters team, on this kind.
    feedback: Option<orbiters_core::feedback::Kind>,
}

/// The sub-tabs are a side list while the cards keep this much beside it: below, a row of tabs over the content.
const CONTENT_MIN: f32 = 600.0;
/// The side list is as wide as its longest name needs (each language its own), within these.
const SIDE_MIN: f32 = 196.0;
const SIDE_MAX: f32 = 272.0;
const SIDE_GAP: f32 = 28.0;
const SIDE_ITEM: f32 = 40.0;
/// How many results show before "Show more results" (the website's twelve).
const RESULTS: usize = 12;
/// How many notices the log shows before "Show more".
const LOG_FIRST: usize = 60;

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    let now = anim::time(&ctx);
    // The controls edit a copy of the settings as published; what they change is saved over the settings as they
    // are by then (`form::save`). Reuse a cached draft on non-interactive frames (scroll/hover/static) when `base`
    // hasn't changed, avoiding ~25 heap String/PathBuf/Vec clones per frame.
    let base = cx.snap.settings.arc();
    let interactive = ctx.input(|i| {
        i.pointer.any_pressed()
            || i.pointer.any_down()
            || i.pointer.any_released()
            || i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Paste(_)
                        | egui::Event::AccessKitActionRequest(_)
                )
            })
    });
    let mut draft = match state.draft_cache.take() {
        Some((cached_base, cached_draft)) if std::sync::Arc::ptr_eq(&cached_base, &base) => cached_draft,
        _ => (*base).clone(),
    };
    let mut asked = Asked::default();

    // A folder chosen in the picker.
    if let Some((which, job)) = state.picker.as_mut() {
        if let Some(choice) = job.take() {
            if let Some(dir) = choice {
                match which {
                    Folder::Sessions => draft.sessions_dir = dir,
                    Folder::Raw => draft.raw_captures_dir = dir,
                    Folder::Videos => draft.video.dir = dir,
                }
                asked.apply = true;
            }
            state.picker = None;
        }
    }

    // Starting with Windows: read on each visit; a write that failed shows what is.
    if state.windows_read != cx.visit {
        state.windows_read = cx.visit;
        // Tests never read this computer's registry.
        state.windows_start = Some(!cfg!(test) && crate::startup::starts_with_windows());
    }
    if let Some(result) = state.windows_job.as_mut().and_then(Job::take) {
        state.windows_job = None;
        if let Err(e) = result {
            cx.toasts.push(&ctx, toast::Kind::Error, tr!("The start with {system} did not change: {error}", system = crate::words::SYSTEM, error = e));
            state.windows_start = Some(crate::startup::starts_with_windows());
        }
    }
    // Starting with SteamVR: told to SteamVR when it runs, kept for its next start otherwise.
    if let Some((on, result)) = state.steamvr_job.as_mut().and_then(|(on, job)| job.take().map(|r| (*on, r))) {
        state.steamvr_job = None;
        match result {
            Ok(told) => {
                draft.startup.steamvr = on;
                draft.startup.steamvr_pending = !told;
                asked.apply = true;
            }
            Err(e) => {
                state.steamvr_shown = None;
                cx.toasts.push(&ctx, toast::Kind::Error, tr!("SteamVR did not take the change: {error}", error = e));
            }
        }
    }
    if state.steamvr_job.is_none() && state.steamvr_shown == Some(base.startup.steamvr) {
        state.steamvr_shown = None;
    }

    let open = open_here(cx);
    let groups_owned = match state.groups_cache.take() {
        Some((o, g)) if o == open => g,
        _ => registry::groups(&open),
    };
    let groups = groups_owned.as_slice();
    if !groups.contains(&state.group) {
        state.group = groups.first().copied().unwrap_or_default();
    }

    let page = ui.max_rect();
    let head = Rect::from_min_size(pos2(page.left() + super::PAD_X, page.top() + cx.top + 8.0), vec2(page.width() - super::PAD_X * 2.0, super::HEADING_SOLO_H));
    // Room for the longest name, its icon and a count of results (cached across frames for same language/groups/scale).
    let side_key = (orbiters_i18n::language(), groups.len(), ctx.pixels_per_point().to_bits());
    let side_w = match state.side_w_cache {
        Some((k, w)) if k == side_key => w,
        _ => {
            let longest = groups.iter().map(|g| widgets::text_size(ui, &Txt::new(g.title(), 13.5).weight(weight::MEDIUM)).x).fold(0.0, f32::max);
            let w = (longest + 42.0 + 14.0 + 36.0).clamp(SIDE_MIN, SIDE_MAX);
            state.side_w_cache = Some((side_key, w));
            w
        }
    };
    let side = head.width() - side_w - SIDE_GAP >= CONTENT_MIN;
    let tabs_r = Rect::from_min_size(pos2(head.left(), head.bottom() + 14.0), vec2(head.width(), 40.0));
    // Under a row of tabs, room enough for what scrolls up under them to be fully blurred by the time it reaches them.
    let content_top = if side { head.bottom() + 20.0 } else { tabs_r.bottom() + 36.0 };
    let content_left = if side { head.left() + side_w + SIDE_GAP } else { head.left() };
    let search_w = (head.width() * 0.48).clamp(220.0, 400.0);
    let search_r = Rect::from_min_size(pos2(head.right() - search_w, head.center().y - 20.0), vec2(search_w, 40.0));

    // The search: Ctrl (⌘) K takes the keys there; while it has them, the arrows move along the results, Enter opens
    // one and Escape clears it (the website's keys).
    let words = if state.query.is_empty() { Vec::new() } else { registry::words(&state.query) };
    let searching = !words.is_empty();
    // Looked for again only while actually searching and when the text, language or gates changed.
    let found = if searching {
        let key = (state.query.clone(), orbiters_i18n::language(), open);
        if state.results.as_ref().is_none_or(|(of, _)| *of != key) {
            let found = registry::search(&state.query, &open);
            state.results = Some((key, found));
        }
        state.results.as_ref().map(|(_, found)| found.clone()).unwrap_or_default()
    } else {
        Vec::new()
    };
    state.limit = state.limit.max(RESULTS);
    let search_focused = state.search_id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
    if search_focused && searching {
        let (down, up) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)));
        let shown = found.len().min(state.limit);
        if shown > 0 {
            if down {
                state.active = (state.active + 1) % shown;
            }
            if up {
                state.active = (state.active + shown - 1) % shown;
            }
            state.keyed |= down || up;
        }
    }
    let focus_search = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
    if super::new_search(&mut state.searched, &state.query) {
        state.active = 0;
        state.limit = RESULTS;
    }
    state.active = state.active.min(found.len().min(state.limit).saturating_sub(1));

    let from = orbiters_ui::blur::next_shape(ui);
    let scroll_region = Rect::from_min_max(pos2(content_left - 16.0, page.top()), page.max);
    let mut su = ui.new_child(UiBuilder::new().max_rect(scroll_region).id_salt("settings-content"));
    su.set_clip_rect(scroll_region.intersect(ui.clip_rect()));
    let mut scroll = egui::ScrollArea::vertical().id_salt(("settings", if searching { None } else { Some(state.group) })).auto_shrink([false, false]);
    if state.drawn != Some(state.group) && !searching {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    let mut chosen: Option<&'static Entry> = None;
    let mut cleared = false;
    let bar = Rect::from_min_max(pos2(page.right() - 14.0, content_top), page.max);
    let scrolled = scroll.scroll_bar_rect(bar).show(&mut su, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 16, right: super::PAD_X as i8, top: 0, bottom: 40 }).show(ui, |ui| {
            ui.add_space(content_top - page.top());
            ui.spacing_mut().item_spacing = vec2(0.0, 20.0);
            if searching {
                results(ui, cx, state, &found, &words, &mut chosen, &mut cleared);
            } else {
                // A new sub-tab's cards enter again (counted from when it was chosen).
                let (entered, visit) = (cx.entered, cx.visit);
                cx.entered = cx.entered.max(state.group_since);
                cx.visit = visit.wrapping_mul(1009).wrapping_add(state.group_visits);
                group_page(ui, cx, state, &base, &mut draft, &mut asked, now);
                cx.entered = entered;
                cx.visit = visit;
            }
        });
    }).state.clamped_offset().y;
    state.drawn = (!searching).then_some(state.group);
    // Down to where the content starts.
    super::under_top(ui, cx, "settings", from, content_top - 6.0, scrolled);

    // Above what scrolls: the heading, the search, the sub-tabs.
    super::heading_in(ui, head, tr("Settings"), None, head.width() - search_w - 24.0);
    let mut su = ui.new_child(UiBuilder::new().max_rect(search_r).id_salt("settings-search"));
    let resp = widgets::search_field_clearable(&mut su, "settings-search-field", &mut state.query, tr("Search every setting…"), search_w);
    state.search_id = Some(resp.id);
    if focus_search {
        resp.request_focus();
    }
    if state.query.is_empty() && !resp.has_focus() {
        let keys = if cfg!(target_os = "macos") { "⌘ K" } else { "Ctrl K" }; // i18n: not shown (key names, as on the keyboard)
        let t = Txt::new(keys, 11.0).color(theme::fg_3());
        let s = widgets::text_size(ui, &t);
        let chip = Rect::from_min_size(pos2(search_r.right() - 14.0 - s.x - 12.0, search_r.center().y - 10.0), vec2(s.x + 12.0, 20.0));
        ui.painter().rect_filled(chip, theme::radius(6.0), theme::white(0.05));
        widgets::text(ui.painter(), chip.center(), Align2::CENTER_CENTER, &t);
    }
    if resp.lost_focus() {
        let (enter, escape) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if enter && searching {
            chosen = chosen.or(found.get(state.active).map(|f| f.entry));
        }
        if escape {
            cleared = true;
        }
    }
    let mut counts_buf = [0usize; 16];
    let counts = &mut counts_buf[..groups.len().min(16)];
    if searching {
        for (slot, g) in counts.iter_mut().zip(groups) {
            *slot = found.iter().filter(|f| f.entry.group == *g).count();
        }
    }
    let picked = if side {
        let r = Rect::from_min_size(pos2(head.left(), content_top), vec2(side_w, page.bottom() - content_top));
        side_list(ui, r, groups, state.group, searching, counts)
    } else {
        tab_row(ui, tabs_r, groups, state.group, searching, counts)
    };
    if let Some(group) = picked {
        state.choose_group(group, now);
    }
    if let Some(entry) = chosen {
        // Hidden until another setting allows it: that setting is the one shown and lit.
        let target = target_of(entry, cx.snap);
        state.choose_group(entry.group, now);
        state.jump = Some(Jump { id: target.id, lit: None, waited: 0, quiet: false });
        state.found = Some(entry.id);
    } else if cleared {
        state.query.clear();
    }

    if asked.free_space {
        cx.go = Some(super::Go::FreeSpace);
    }
    if let Some(kind) = asked.feedback {
        cx.go = Some(super::Go::Feedback(kind));
    }
    if asked.want_log {
        state.log_open = !state.log_open;
        if state.log_open {
            cx.ctl.request_worker_log();
        }
    }
    if asked.quit {
        cx.ctl.quit();
    }
    if asked.apply {
        form::save(cx.ctl, &base, &draft);
    } else if !interactive && state.picker.is_none() && state.steamvr_job.is_none() {
        state.draft_cache = Some((base, draft));
    }
    state.groups_cache = Some((open, groups_owned));
    super::uninstall_offer::show(&ctx, cx.ctl, cx.snap, &mut state.uninstall);
}

/// Which of the registry's gates are open here.
fn open_here(cx: &Cx) -> Open {
    open_of(cx.snap, cx.gpu.map(|g| &g.adapter).filter(|a| a.choice).map(|a| a.integrated))
}

/// [`open_here`] for a snapshot, and whether the window's GPU can be chosen (and is the integrated one).
fn open_of(snap: &Snapshot, gpu_integrated: Option<bool>) -> Open {
    Open {
        video_recording: snap.video_settings(),
        bridge: orbiters_core::here::HERE.bridge && snap.bridge.shown() && snap.bridge.part.installed(),
        bridge_absent: orbiters_core::here::HERE.bridge && snap.bridge.shown() && !snap.bridge.part.installed(),
        // b1203: the card always shows; when its form cannot be offered it says why in words (`vrchat_account_blocked`),
        // so Home's "Sign in to VRChat" never lands on a page whose only button is another sign-in.
        vrchat_login: true,
        gpu_choice: gpu_integrated.is_some(),
        gpu_split: gpu_integrated == Some(false),
        avatar_gun: snap.settings.avatar_gun.changed_once,
        // Only after a positive capability response for this account.
        devices: super::settings_devices::offered(&snap.devices),
        other_tools: orbiters_core::other_tools::TOOLS.map(|t| snap.other_tools.rows.iter().any(|r| r.tool == t)),
        tool_backup: snap.other_tools.rows.iter().any(|r| r.has_copy()),
        mac_vr: {
            let vr = &snap.launcher.vr;
            let has = |f: fn(&orbiters_core::mac_vr::VrStatus) -> bool| vr.offered && vr.status.as_ref().is_some_and(f);
            [vr.offered, has(|s| s.pack.installed || s.tools.installed), has(|s| s.app.as_ref().is_some_and(|app| app.installed))]
        },
    }
}

/// The sub-tabs down the side, the one shown lit (the app's own navigation, smaller): the one pressed, if any. While a
/// search is typed none is lit, and each says how many of the results are in it.
fn side_list(ui: &mut Ui, rect: Rect, groups: &[Group], shown: Group, searching: bool, counts: &[usize]) -> Option<Group> {
    let ctx = ui.ctx().clone();
    let id = Id::unique("settings-side-list");
    let item = |i: usize| Rect::from_min_size(pos2(rect.left(), rect.top() + i as f32 * (SIDE_ITEM + 4.0)), vec2(rect.width(), SIDE_ITEM));
    let active = groups.iter().position(|g| *g == shown).unwrap_or(0);
    let lit = anim::toggle(&ctx, id.with("lit"), !searching, Spring::SOFT);
    let y = anim::value(&ctx, id.with("pill"), item(active).top() - rect.top(), Spring::BOUNCY);
    let pill = Rect::from_min_size(pos2(rect.left(), rect.top() + y), vec2(rect.width(), SIDE_ITEM));
    let p = ui.painter();
    if orbiters_ui::retro::on() {
        p.rect_filled(pill, theme::radius(12.0), theme::alpha(theme::accent(), lit));
    } else {
        p.rect_filled(pill, theme::radius(12.0), theme::white(0.07 * lit));
        p.rect_filled(Rect::from_center_size(pos2(pill.left() + 1.5, pill.center().y), vec2(3.0, 18.0)), theme::radius(1.5), theme::alpha(theme::accent(), lit));
    }
    let mut picked = None;
    for (i, group) in groups.iter().enumerate() {
        let r = item(i);
        let resp = ui.interact(r, id.with(("item", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if widgets::pressed(&resp) {
            picked = Some(*group);
        }
        let on = *group == shown && !searching;
        let none = searching && counts.get(i).copied().unwrap_or(0) == 0;
        let target = if on { egui::Color32::WHITE } else if resp.hovered() { theme::fg_2() } else if none { theme::fg_4() } else { theme::fg_3() };
        let fg = anim::color(&ctx, id.with(("fg", i)), target, Spring::SNAPPY);
        let icon_c = anim::color(&ctx, id.with(("ic", i)), if on { theme::accent() } else { target }, Spring::SNAPPY);
        let p = ui.painter();
        if on {
            widgets::icon_fill(p, pos2(r.left() + 22.0, r.center().y), group.icon(), 16.0, icon_c);
        } else {
            widgets::icon(p, pos2(r.left() + 22.0, r.center().y), group.icon(), 16.0, icon_c);
        }
        let count = counts.get(i).copied().unwrap_or(0);
        let mut room = r.width() - 46.0 - 12.0;
        // While searching: how many results each has, where it has any.
        if searching && count > 0 {
            let t = Txt::new(count.to_string(), 11.0).color(theme::fg_2());
            let s = widgets::text_size(ui, &t);
            let badge = Rect::from_min_size(pos2(r.right() - 10.0 - s.x - 14.0, r.center().y - 10.0), vec2(s.x + 14.0, 20.0));
            ui.painter().rect_filled(badge, theme::radius(10.0), theme::alpha(theme::accent(), 0.16));
            widgets::text(ui.painter(), badge.center(), Align2::CENTER_CENTER, &t);
            room -= badge.width() + 8.0;
        }
        widgets::text_truncated(ui.painter(), pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(group.title()), 13.0 + 0.5 * f32::from(!orbiters_ui::retro::on())).weight(weight::MEDIUM).color(fg), room);
    }
    picked
}

/// The sub-tabs in a row over the content, in a narrow window: the one shown with its name, the others by their icon
/// (their name on hover), as the app's page tabs are while a capture shows.
fn tab_row(ui: &mut Ui, rect: Rect, groups: &[Group], shown: Group, searching: bool, counts: &[usize]) -> Option<Group> {
    let ctx = ui.ctx().clone();
    let id = Id::unique("settings-tab-row");
    let gap = 6.0;
    let icon_w = 40.0;
    let others = groups.len().saturating_sub(1) as f32;
    // The shown tab gets what its name needs, up to what the others leave.
    let name = Txt::new(orbiters_ui::retro::caps(shown.title()), 13.5).weight(weight::MEDIUM);
    let room = (rect.width() - others * (icon_w + gap)).max(icon_w);
    let wanted = (widgets::text_size(ui, &name).x + 58.0).min(room);
    let mut x = rect.left();
    let mut picked = None;
    for (i, group) in groups.iter().enumerate() {
        let on = *group == shown && !searching;
        let w = anim::value(&ctx, id.with(("w", i)), if *group == shown { wanted } else { icon_w }, Spring::SNAPPY);
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
        x += w + gap;
        let resp = ui.interact(r, id.with(("tab", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let resp = if *group == shown { resp } else { resp.on_hover_text(group.title()) };
        if widgets::pressed(&resp) {
            picked = Some(*group);
        }
        let hover = anim::toggle(&ctx, id.with(("hover", i)), resp.hovered(), Spring::SNAPPY);
        let lit = anim::toggle(&ctx, id.with(("lit", i)), on, Spring::SOFT);
        let p = ui.painter();
        if orbiters_ui::retro::on() {
            p.rect_filled(r, theme::radius(12.0), theme::mix(theme::ink_850(), theme::accent(), lit));
        } else {
            p.rect_filled(r, theme::radius(12.0), theme::white(0.03 + 0.04 * lit + 0.03 * hover));
        }
        if lit > 0.01 && !orbiters_ui::retro::on() {
            p.rect_filled(Rect::from_center_size(pos2(r.center().x, r.bottom() - 1.5), vec2(18.0, 3.0)), theme::radius(1.5), theme::alpha(theme::accent(), lit));
        }
        let c = if on { theme::accent() } else if resp.hovered() { theme::fg_2() } else { theme::fg_3() };
        let icon_at = if *group == shown { pos2(r.left() + 20.0, r.center().y) } else { r.center() };
        if on {
            widgets::icon_fill(p, icon_at, group.icon(), 16.0, c);
        } else {
            widgets::icon(p, icon_at, group.icon(), 16.0, c);
        }
        if *group == shown && w > icon_w + 12.0 {
            let fg = if on { egui::Color32::WHITE } else { theme::fg_2() };
            widgets::text_truncated(p, pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(group.title()), 13.5).weight(weight::MEDIUM).color(fg), w - 50.0);
        }
        let count = counts.get(i).copied().unwrap_or(0);
        if searching && count > 0 {
            let dot = pos2(r.right() - 8.0, r.top() + 8.0);
            p.circle_filled(dot, 4.0, theme::accent());
        }
    }
    picked
}

/// The results of a search, best first, in one card: each with its sub-tab and card above its title, what it does
/// under it, the words found marked; the one the arrow keys are on lit. None: what to try instead.
fn results(ui: &mut Ui, cx: &Cx, state: &mut State, found: &[Found], words: &[String], chosen: &mut Option<&'static Entry>, cleared: &mut bool) {
    if found.is_empty() {
        section(ui, cx, 0, icons::MAGNIFYING_GLASS, tr("No matching settings"), Some(tr(NO_RESULTS)), |ui| {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            let mut bu = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(egui::Align::Center)));
            if Button::new(tr("Clear the search")).icon(icons::X).variant(Variant::Secondary).size(Size::Sm).show(&mut bu).clicked() {
                *cleared = true;
            }
            ui.add_space(8.0);
        });
        return;
    }
    let title = tr_n("{count} matching setting", "{count} matching settings", found.len() as u64);
    let keys = tr("↑ ↓ to move, Enter to open, Esc to clear");
    let shown = found.len().min(state.limit);
    // The pointer picks the lit result only as it moves: one left over a row never takes it back from the arrows.
    let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
    #[cfg(test)]
    state.result_rects.clear();
    section(ui, cx, 0, icons::MAGNIFYING_GLASS, &title, Some(keys), |ui| {
        ui.add_space(6.0);
        for (i, f) in found.iter().take(shown).enumerate() {
            let needs = hidden_by(f.entry, cx.snap);
            let picked = result_row(ui, f, words, i == state.active, needs);
            #[cfg(test)]
            state.result_rects.push(picked.rect);
            if i == state.active && state.keyed {
                ui.scroll_to_rect(picked.rect, None);
            }
            if picked.hovered && moved {
                state.active = i;
            }
            if picked.pressed {
                *chosen = Some(f.entry);
            }
        }
        state.keyed = false;
        if found.len() > shown {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            let mut bu = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(egui::Align::Center)));
            if Button::new(tr("Show more results")).variant(Variant::Ghost).size(Size::Sm).show(&mut bu).clicked() {
                state.limit += RESULTS;
            }
        }
        ui.add_space(6.0);
    });
}

const NO_RESULTS: &str = mark("Try another word, or the name of a feature: microphone, VR, language, update.");

struct RowPick {
    rect: Rect,
    hovered: bool,
    pressed: bool,
}

/// What hides `entry` here, when it is hidden: the setting it needs, and what is actually not so (in English).
fn hidden_by(entry: &Entry, snap: &Snapshot) -> Option<(registry::Needs, &'static str)> {
    entry.needs.and_then(|n| (n.unmet)(snap).map(|when| (n, when)))
}

/// The setting a result or a link brings into view: itself, or, while it is hidden, the setting that shows it (followed
/// up the chain).
pub(super) fn target_of(entry: &'static Entry, snap: &Snapshot) -> &'static Entry {
    let mut at = entry;
    for _ in 0..4 {
        match hidden_by(at, snap).and_then(|(n, _)| registry::entry(n.parent)) {
            Some(parent) => at = parent,
            None => break,
        }
    }
    at
}

/// One result; where it is, whether it is hovered or pressed. A setting hidden until another allows it says so.
fn result_row(ui: &mut Ui, f: &Found, words: &[String], active: bool, needs: Option<(registry::Needs, &'static str)>) -> RowPick {
    let e = f.entry;
    let width = ui.available_width();
    let text_w = width - 28.0 - 32.0;
    let title_text = e.shown(e.title);
    let place = if e.card == e.title { e.group.title().to_string() } else { format!("{} › {}", e.group.title(), e.shown_card()) };
    let crumb = ui.painter().layout_job(marked(&place, words, Txt::new("", 11.5).color(theme::fg_3()), text_w, 1));
    let title = ui.painter().layout_job(marked(title_text, words, Txt::new("", 14.0).weight(weight::MEDIUM), text_w, 2));
    let about = (!e.about.is_empty()).then(|| ui.painter().layout_job(marked(tr(e.about), words, Txt::new("", 12.0).color(theme::fg_3()).line_height(17.0), text_w, 2)));
    let related = (f.by_keyword && !e.keywords.is_empty())
        .then(|| ui.painter().layout_job(marked(&tr!("Related: {words}", words = tr(e.keywords)), words, Txt::new("", 11.5).color(theme::fg_4()), text_w, 1)));
    let hidden = needs.map(|(_, when)| ui.painter().layout_job(Txt::new(format!("↳ {}", tr(when)), 11.5).color(theme::WARN).job(text_w)));
    let h = 12.0
        + crumb.size().y
        + 3.0
        + title.size().y
        + about.as_ref().map_or(0.0, |g| 3.0 + g.size().y)
        + related.as_ref().map_or(0.0, |g| 3.0 + g.size().y)
        + hidden.as_ref().map_or(0.0, |g| 4.0 + g.size().y)
        + 12.0;
    let (r, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if !ui.is_rect_visible(r) {
        return RowPick { rect: r, hovered: false, pressed: false };
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let lit = anim::toggle(ui.ctx(), resp.id.with("lit"), active, Spring::SNAPPY);
    let p = ui.painter();
    if lit > 0.01 {
        p.rect_filled(r, theme::radius(12.0), theme::alpha(theme::accent(), 0.10 * lit));
    }
    let mut y = r.top() + 12.0;
    let x = r.left() + 14.0;
    let crumb_h = crumb.size().y;
    p.galley(pos2(x, y), crumb, theme::fg_3());
    y += crumb_h + 3.0;
    let title_h = title.size().y;
    p.galley(pos2(x, y), title, theme::fg());
    y += title_h;
    if let Some(g) = about {
        y += 3.0;
        let gh = g.size().y;
        p.galley(pos2(x, y), g, theme::fg_3());
        y += gh;
    }
    if let Some(g) = related {
        y += 3.0;
        let gh = g.size().y;
        p.galley(pos2(x, y), g, theme::fg_4());
        y += gh;
    }
    if let Some(g) = hidden {
        p.galley(pos2(x, y + 4.0), g, theme::WARN);
    }
    widgets::icon(p, pos2(r.right() - 22.0, r.center().y), icons::ARROW_RIGHT, 14.0, theme::mix(theme::fg_4(), theme::accent(), lit));
    RowPick { rect: r, hovered: resp.hovered(), pressed: widgets::pressed(&resp) }
}

/// `text` laid out in `look`'s font and colour, the words of the search on a tint of the accent.
fn marked(text: &str, words: &[String], look: Txt, width: f32, rows: usize) -> egui::text::LayoutJob {
    let base = look.format();
    let mut lit = base.clone();
    lit.background = theme::alpha(theme::accent(), 0.26);
    lit.color = theme::fg();
    let mut job = egui::text::LayoutJob::default();
    let mut at = 0;
    for m in registry::marks(text, words) {
        if m.start > at {
            job.append(&text[at..m.start], 0.0, base.clone());
        }
        job.append(&text[m.clone()], 0.0, lit.clone());
        at = m.end;
    }
    if at < text.len() || text.is_empty() {
        job.append(&text[at..], 0.0, base);
    }
    job.wrap.max_width = width;
    job.wrap.max_rows = rows;
    job
}

/// A sub-tab: its name and what is in it, the setting the search opened, then its cards. Each card and each of its rows
/// is noted as it is drawn: the setting a link asks for is found among them, brought into view and lit.
fn group_page(ui: &mut Ui, cx: &mut Cx, state: &mut State, base: &Settings, draft: &mut Settings, asked: &mut Asked, now: f64) {
    let group = state.group;
    super::block(ui, cx, 0, 48.0, |ui, r| {
        let p = ui.painter();
        widgets::text(p, pos2(r.left() + 2.0, r.top() + 13.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(group.title()), 20.0).weight(weight::SEMIBOLD).tracking(-0.01));
        widgets::text_truncated(p, pos2(r.left() + 2.0, r.top() + 38.0), Align2::LEFT_CENTER, &Txt::new(group.about(), 12.5).color(theme::fg_3()), r.width() - 4.0);
    });
    // A link to a setting hidden until another allows it lands on that one.
    if let Some(jump) = state.jump.as_mut().filter(|j| j.lit.is_none()) {
        if let Some(entry) = registry::entry(jump.id) {
            jump.id = target_of(entry, cx.snap).id;
        }
    }
    if let Some(entry) = state.found.and_then(registry::entry).filter(|e| e.group == group) {
        let when = hidden_by(entry, cx.snap).map(|(_, when)| tr(when));
        if found_banner(ui, entry, when) {
            state.found = None;
        }
    }
    let need_records = cfg!(test) || state.jump.is_some();
    if need_records {
        let ((cards, rows), controls) = widgets::record_controls(|| widgets::record_fields(|| group_cards(ui, cx, state, base, draft, asked)));
        let card_of = |at: egui::Pos2| cards.iter().find(|(_, c)| c.contains(at)).map_or("", |(n, _)| *n);
        #[cfg(test)]
        {
            state.seen = rows.iter().map(|r| (card_of(r.rect.center()), r.label.clone(), r.rect)).collect();
            state.seen_cards = cards.clone();
            state.seen_fields = rows.iter().map(|r| (r.label.clone(), r.control, r.text_width)).collect();
            state.seen_controls = controls.iter().filter(|c| c.rect.is_positive()).map(|c| (card_of(c.rect.center()), c.key.clone(), c.rect)).collect();
            state.seen_kinds = controls.iter().filter(|c| c.rect.is_positive()).map(|c| c.kind).collect();
        }
        let _ = &card_of;
        light(ui, state, &cards, &rows, &controls, now);
    } else {
        let _ = group_cards(ui, cx, state, base, draft, asked);
    }
    if state.group == Group::N4n0 {
        let ctx = ui.ctx().clone();
        super::n4n0::over_page(&ctx, cx, &mut state.n4n0);
    }
}

/// Above a sub-tab, the setting the search opened in it: where it is, and a cross. True when it is dismissed.
fn found_banner(ui: &mut Ui, entry: &Entry, when: Option<&str>) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(orbiters_ui::layout::SECTION_ALONE_MAX), 44.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, theme::radius(14.0), theme::alpha(theme::accent(), 0.08));
    widgets::icon(p, pos2(r.left() + 20.0, r.center().y), icons::MAGNIFYING_GLASS, 14.0, theme::accent());
    let place = if entry.card == entry.title { entry.group.title().to_string() } else { format!("{} › {}", entry.group.title(), entry.shown_card()) };
    let t = widgets::text_truncated(p, pos2(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(format!("{place} › "), 12.5).color(theme::fg_3()), r.width() * 0.5);
    let n = widgets::text_truncated(p, pos2(t.right(), r.center().y), Align2::LEFT_CENTER, &Txt::new(entry.shown(entry.title), 12.5).weight(weight::SEMIBOLD), r.right() - t.right() - 52.0);
    // Hidden until another setting allows it: what it needs, beside it (that setting is the one lit).
    if let Some(when) = when {
        widgets::text_truncated(p, pos2(n.right() + 10.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(when, 12.0).color(theme::WARN), (r.right() - n.right() - 62.0).max(0.0));
    }
    let x = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(28.0, 28.0));
    widgets::IconButton::new(icons::X, tr("Dismiss")).size(28.0, 13.0).id_salt("settings-found-dismiss").show_at(ui, x).clicked()
}

/// Brings the setting a link asked for into view, the frame its card is drawn, and lights it for a moment: its row on a
/// soft tint of the accent behind its text, or a whole card ringed.
fn light(ui: &mut Ui, state: &mut State, cards: &[(&'static str, Rect)], rows: &[widgets::FieldRow], controls: &[widgets::ControlMark], now: f64) {
    let Some(jump) = state.jump.as_mut() else { return };
    let Some(entry) = registry::entry(jump.id).filter(|e| e.group == state.group) else {
        state.jump = None;
        return;
    };
    let card = cards.iter().find(|(c, r)| *c == entry.card && r.height() > 1.0).map(|(_, r)| *r);
    let row = card.filter(|_| !entry.whole).and_then(|c| rows.iter().find(|r| c.contains(r.rect.center()) && entry.has_row(&r.label)));
    // A setting that is a control of its own (a slider, chips): the controls of it drawn in its card, together.
    let control = card.filter(|_| row.is_none() && !entry.whole).and_then(|c| {
        controls.iter().filter(|m| m.rect.is_positive() && c.contains(m.rect.center()) && entry.controls.contains(&m.key.as_str())).map(|m| m.rect).reduce(|a, b| a.union(b))
    });
    let Some(target) = row.map(|r| r.rect).or(control).or(card) else {
        // Not drawn (yet): a card can come a frame late; after half a second the sub-tab alone is shown.
        jump.waited += 1;
        if jump.waited > 30 {
            state.jump = None;
        }
        return;
    };
    let lit = *jump.lit.get_or_insert_with(|| {
        ui.scroll_to_rect(target, Some(egui::Align::Center));
        now
    });
    let k = glow(now - lit);
    if k <= 0.0 || jump.quiet {
        state.jump = None;
        return;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    match row {
        Some(row) => {
            let r = row.rect.expand2(vec2(12.0, -2.0));
            let (painter, slot) = &row.behind;
            painter.set(*slot, egui::Shape::rect_filled(r, theme::radius(12.0), theme::alpha(theme::accent(), 0.14 * k)));
            ui.painter().rect_stroke(r, theme::radius(12.0), egui::Stroke::new(1.0, theme::alpha(theme::accent(), 0.45 * k)), egui::StrokeKind::Inside);
        }
        None if control.is_some() => {
            let r = target.expand(6.0);
            ui.painter().rect_filled(r, theme::radius(12.0), theme::alpha(theme::accent(), 0.10 * k));
            ui.painter().rect_stroke(r, theme::radius(12.0), egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.6 * k)), egui::StrokeKind::Outside);
        }
        None => {
            for (grow, a) in [(2.0, 0.8), (6.0, 0.18), (10.0, 0.07)] {
                ui.painter().rect_stroke(target.expand(grow), theme::radius(theme::CARD_RADIUS + grow), egui::Stroke::new(2.0, theme::alpha(theme::accent(), a * k)), egui::StrokeKind::Outside);
            }
        }
    }
}

/// How lit a setting brought into view is, `t` seconds after: up at once, held, then gone by three seconds.
pub(crate) fn glow(t: f64) -> f32 {
    let t = t as f32;
    if t < 0.18 {
        (t / 0.18).max(0.05)
    } else if t < 2.2 {
        1.0
    } else {
        (1.0 - (t - 2.2) / 0.8).max(0.0)
    }
}

/// Draws card `key` (its English title `card`) in its column, and notes where it went.
fn place(m: &mut super::Masonry, cards: &mut Vec<(&'static str, Rect)>, key: usize, card: &'static str, f: impl FnOnce(&mut Ui) -> bool) -> bool {
    m.add(key, |ui| {
        let r = ui.scope(f);
        cards.push((card, r.response.rect));
        r.inner
    })
}

/// The cards of the sub-tab shown, and where each went.
fn group_cards(ui: &mut Ui, cx: &mut Cx, state: &mut State, base: &Settings, draft: &mut Settings, asked: &mut Asked) -> Vec<(&'static str, Rect)> {
    let ctx = ui.ctx().clone();
    let snap = cx.snap;
    let here = orbiters_core::here::HERE;
    let mut cards = Vec::new();
    // One column of wide cards: a preview and pictures to choose from.
    if state.group == Group::Appearance {
        asked.apply |= super::appearance::cards(ui, cx, &mut state.appearance, draft, &mut cards);
        return cards;
    }
    let masonry_salt = match state.group {
        Group::Account => "settings-account",
        Group::Appearance => "settings-appearance",
        Group::N4n0 => "settings-n4n0",
        Group::Voice => "settings-voice",
        Group::Vr => "settings-vr",
        Group::Capture => "settings-capture",
        Group::Vrchat => "settings-vrchat",
        Group::Language => "settings-language",
        Group::Privacy => "settings-privacy",
        Group::App => "settings-app",
    };
    let mut m = super::Masonry::new(ui, masonry_salt);
    let c = &mut cards;
    let mut apply = false;
    match state.group {
        Group::Account => {
            place(&mut m, c, 1, mark("Orbiters account"), |ui| {
                account(ui, cx, &mut state.confirm_sign_out);
                false
            });
            place(&mut m, c, 2, mark("VRChat account"), |ui| {
                vrchat_account(ui, cx, &mut state.vrchat);
                false
            });
            place(&mut m, c, 3, super::vrchat_link_card::CARD, |ui| {
                super::vrchat_link_card::settings_card(ui, cx, &mut state.vrchat_link_confirm);
                false
            });
            // Absent where this computer cannot keep its keys safely or Orbiters does not offer it: nothing of it shows.
            if open_here(cx).lets(registry::Gate::Devices) {
                place(&mut m, c, 4, mark("My devices"), |ui| {
                    super::settings_devices::card(ui, cx, 4, &mut state.devices);
                    false
                });
            }
        }
        Group::N4n0 => {
            // Footprint (memory switches) and Live (N4N0 vs VRChat graphs) first so they are in view at the top of the page.
            apply |= super::n4n0::usage_cards(&mut m, cx, &mut state.n4n0, 1, c, draft);
            apply |= place(&mut m, c, 3, "N4N0", |ui| super::settings_n4n0::n4n0_card(ui, cx, 3, base, draft, &mut state.texts));
            apply |= place(&mut m, c, 4, mark("Pose across avatars"), |ui| super::settings_n4n0::pose_carry_card(ui, cx, 4, draft));
            apply |= place(&mut m, c, 5, mark("N4N0's menu"), |ui| super::settings_n4n0::menu_card(ui, cx, 5, draft));
            apply |= place(&mut m, c, 6, mark("Calls"), |ui| super::settings_n4n0::calls_card(ui, cx, 6, draft));
            if crate::hand_player::SUPPORTED && open_here(cx).lets(registry::PLAYER_LIGHT_GATE) {
                apply |= place(&mut m, c, 7, crate::hand_player::SETTINGS_TITLE, |ui| super::settings_n4n0::hand_player_card(ui, cx, 7, draft));
            }
            // Only once a gun changed this avatar (its notice said so): it comes in then with its entrance, under the others.
            if open_here(cx).lets(registry::Gate::AvatarGunChanged) {
                apply |= place(&mut m, c, 7, super::avatar_gun::TITLE, |ui| super::settings_n4n0::avatar_gun_card(ui, cx, 7, draft));
            }
            // What the N4N0 tab showed, under the settings (batch 1201 D: the tab is Social now).
            super::n4n0::cards(&mut m, cx, &mut state.n4n0, 7, c);
        }
        Group::Voice => {
            apply |= place(&mut m, c, 1, mark("Assistant"), |ui| super::settings_n4n0::assistant_card(ui, cx, 1, draft));
            apply |= place(&mut m, c, 2, mark("N4N0's ears"), |ui| super::settings_n4n0::ears_card(ui, cx, 2, draft, &mut state.ears_mic));
            // Setting Windows' default is Windows' alone.
            if cfg!(windows) {
                place(&mut m, c, 3, mark("Microphones"), |ui| {
                    super::mic_grid::card(ui, cx, 3, &mut state.mic_grid);
                    false
                });
            }
            // Round 8: the notification sounds.
            apply |= place(&mut m, c, 4, mark("Sounds"), |ui| super::settings_sounds::card(ui, cx, 4, draft));
        }
        Group::Vr => {
            let mut smoothing_reset = false;
            let mut allow = None;
            if here.around() {
                apply |= place(&mut m, c, 1, registry::CARD_AROUND, |ui| {
                    let mut apply = false;
                    let beside = if orbiters_core::here::camera_frames() { tr("Orbiters beside VRChat's Quick Menu, its wheel and its camera") } else { tr("Orbiters beside VRChat's Quick Menu and its wheel") };
                    section(ui, cx, 1, icons::STACK, tr(registry::CARD_AROUND), Some(beside), |ui| {
                        apply = orbit_settings(ui, snap, &mut draft.orbit, (&mut state.closing, draft.reduce_motion), &mut smoothing_reset, &mut allow);
                    });
                    apply
                });
                if let Some(needs) = allow {
                    cx.ctl.orbit_allow(needs);
                }
                if smoothing_reset {
                    cx.toasts.push(&ctx, toast::Kind::Info, tr("Smoothing back to the values measured to match VRChat"));
                }
            }
            if here.steam_vr {
                apply |= place(&mut m, c, 2, registry::CARD_HEADSET, |ui| headset_card(ui, cx, 2, draft));
            }
            if here.steam_vr && here.sound {
                apply |= place(&mut m, c, 3, mark("When SteamVR starts"), |ui| super::vr_audio::show(ui, cx, 3, &mut state.vr_audio, &mut draft.vr_audio));
            }
            // Last: what a power user may check or adjust of the placing, never needed (owner, 2026-12-19).
            if here.steam_vr {
                apply |= place(&mut m, c, 4, registry::CARD_CALIBRATION, |ui| calibration_card(ui, cx, 4, draft));
            }
        }
        Group::Capture => {
            apply |= place(&mut m, c, 1, mark("Capture"), |ui| capture_card(ui, cx, 1, base, draft, &mut state.texts));
            if snap.video_settings() {
                apply |= place(&mut m, c, 2, mark("Video recording"), |ui| video_card(ui, cx, 2, &ctx, draft, state));
            }
            apply |= place(&mut m, c, 3, mark("VRChat and OSC"), |ui| osc_card(ui, cx, 3, draft));
            if here.camera_frames {
                apply |= place(&mut m, c, 4, mark("Performance"), |ui| performance_card(ui, cx, 4, draft, &mut state.mic));
            }
            apply |= place(&mut m, c, 5, mark("Storage"), |ui| storage_card(ui, cx, 5, &ctx, draft, state, asked));
            apply |= place(&mut m, c, 6, mark("Database backup"), |ui| super::db_backup_card::card(ui, cx, 6, &mut state.db_backup, draft));
            super::other_tools_card::look(cx, &mut state.other_tools);
            apply |= place(&mut m, c, 7, super::other_tools_card::CARD, |ui| super::other_tools_card::card(ui, cx, 7, &mut state.other_tools, draft));
        }
        Group::Vrchat => {
            if here.steam_vr {
                // One control someone comes for, first.
                apply |= place(&mut m, c, 1, mark("FPS booster"), |ui| super::booster_card::card(ui, cx, 1, &mut state.booster, draft));
            }
            if here.vrchat_runs && here.starts_vrchat {
                // How Home's Play buttons start VRChat.
                apply |= place(&mut m, c, 2, mark("Play VRChat"), |ui| super::launch_card::card(ui, cx, 2, draft));
            }
            if here.performance {
                place(&mut m, c, 3, mark("Performance report"), |ui| {
                    section(ui, cx, 3, icons::GAUGE, tr("Performance report"), Some(tr("What N4N0 measured, for when VRChat or your computer lags")), |ui| {
                        // A hint's row is named by what it advises: not a setting of its own.
                        widgets::unrecorded(|| super::perf_card::show(ui, cx.ctl, snap));
                    });
                    false
                });
            }
            // Only for an account the server says has it: nobody else sees a trace of it. On a Mac too, where VRChat runs
            // under Obelisk's engine: what it can do there is its capabilities' to say. In a build without it, that it is not included.
            if snap.bridge.shown() && here.bridge {
                apply |= place(&mut m, c, 4, mark("Experimental"), |ui| super::experimental::show(ui, cx, 4, &mut state.experimental, &mut draft.experimental));
            }
            // A Mac: how Home's Play starts VRChat there (its picture detail).
            #[cfg(target_os = "macos")]
            {
                apply |= place(&mut m, c, 2, mark("Play VRChat"), |ui| super::launch_card::card(ui, cx, 2, draft));
            }
            // What VRChat on this very computer gives (Spout, its log, SteamVR) has no settings where it cannot run.
            if !here.vrchat_runs {
                apply |= place(&mut m, c, 5, mark("VRChat on your network"), |ui| widgets::unrecorded(|| super::network::card(ui, cx, 5, &mut state.network, draft)));
            }
        }
        Group::Appearance => {}
        Group::Language => {
            apply |= place(&mut m, c, 1, mark("Language"), |ui| super::language_card::card(ui, cx, 1, draft));
            if here.reads() {
                apply |= place(&mut m, c, 2, registry::CARD_TRANSLATION, |ui| super::translate_card::card(ui, cx, 2, draft));
            }
        }
        Group::Privacy => {
            // (The statistics are counted wherever the app runs; the rest is of VRChat on this computer.)
            apply |= place(&mut m, c, 1, registry::CARD_PRIVACY, |ui| privacy_card(ui, cx, 1, draft));
            if here.mismatch_buttons {
                apply |= place(&mut m, c, 2, mark("Beta feedback"), |ui| super::beta_feedback::card(ui, cx, 2, &mut state.beta, draft));
            }
            place(&mut m, c, 3, registry::CARD_FEEDBACK, |ui| {
                asked.feedback = asked.feedback.or(feedback_card(ui, cx, 3));
                false
            });
        }
        Group::App => {
            apply |= place(&mut m, c, 1, mark("Interface"), |ui| interface_card(ui, cx, 1, draft));
            if here.autostart {
                place(&mut m, c, 2, mark("Start"), |ui| {
                    start_card(ui, cx, 2, state, &ctx);
                    false
                });
            }
            apply |= place(&mut m, c, 3, mark("About"), |ui| about_card(ui, cx, 3, draft, state, asked));
            place(&mut m, c, 4, mark("Log"), |ui| {
                let shown = &mut state.log_shown;
                section(ui, cx, 4, icons::SCROLL, tr("Log"), Some(tr("Every notice, warning and error N4N0 showed, kept here")), |ui| notice_log(ui, shown));
                false
            });
        }
    }
    m.finish(ui);
    asked.apply |= apply;
    cards
}

fn capture_card(ui: &mut Ui, cx: &Cx, index: usize, base: &Settings, draft: &mut Settings, texts: &mut Texts) -> bool {
    let snap = cx.snap;
    let mut apply = false;
    section(ui, cx, index, icons::GAUGE, tr("Capture"), Some(tr("How frames become a session")), |ui| {
        if orbiters_core::here::camera_frames() {
            let kf = &mut draft.keyframes;
            widgets::field(ui, tr("Keyframe distance"), Some(tr("A new lossless keyframe after the camera moves this far.")), 284.0, |ui| {
                apply |= widgets::slider(ui, "kf-distance", &mut kf.min_translation, 0.05..=2.0, 0.05, |v| format!("{v:.2} m"));
            });
            widgets::separator(ui);
            widgets::field(ui, tr("Keyframe turn"), Some(tr("…or after it turns this much.")), 284.0, |ui| {
                apply |= widgets::slider(ui, "kf-turn", &mut kf.min_rotation_deg, 2.0..=60.0, 1.0, |v| format!("{v:.0}°"));
            });
            widgets::separator(ui);
            widgets::field(ui, tr("Keyframe interval"), Some(tr("…or after this long, whatever happens.")), 284.0, |ui| {
                apply |= widgets::slider(ui, "kf-interval", &mut kf.max_interval_s, 0.25..=10.0, 0.25, |v| format!("{v:.2} s"));
            });
            widgets::separator(ui);
            widgets::field(ui, tr("New session on world change"), Some(tr("Each VRChat world gets its own session while you record.")), 48.0, |ui| {
                apply |= widgets::toggle(ui, "split", &mut draft.split_on_world_change);
            });
            widgets::separator(ui);
            let placeholder = snap.sources.first().map(|s| s.name.clone()).unwrap_or_else(|| "VRChat".into());
            let (room, field) = form::text_row_width(ui, ui.available_width(), 208.0);
            widgets::field(ui, tr("Spout sender"), Some(tr("Leave empty to pick VRChat's Stream camera automatically.")), room, |ui| {
                if let Some(text) = form::text_row(ui, texts, "spout-sender", &base.spout_sender, &placeholder, field, false) {
                    draft.spout_sender = text;
                    apply = true;
                }
            });
            if !snap.sources.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for s in &snap.sources {
                        if source_chip(ui, "spout-source", &format!("{} · {}×{}", s.name, s.width, s.height), draft.spout_sender == s.name).clicked() {
                            draft.spout_sender = s.name.clone();
                            texts.forget("spout-sender");
                            apply = true;
                        }
                    }
                });
                ui.add_space(8.0);
            }
            widgets::separator(ui);
        }
        if orbiters_core::here::HERE.vrchat_runs {
            let places = [
                SegOption::new(WhilePlaying::GraphicsCard, tr("Graphics card"))
                    .hint(tr("Fastest; in VR it trains in the time VRChat's frames leave idle, on the desktop on at most a third of the card, so slower while the game runs")),
                SegOption::new(WhilePlaying::IntegratedGpu, tr("Integrated GPU")).hint(tr("About 40 times slower, and VRChat keeps its frame rate; once VRChat closes it starts again on the graphics card")),
                SegOption::new(WhilePlaying::AfterVrchat, tr("After VRChat")).hint(tr("Reconstructions wait until VRChat closes or the headset has been off a minute")),
            ];
            widgets::field(
                ui,
                tr("Reconstruct while VRChat runs"),
                Some(tr("On the graphics card training gives way to VRChat's frames; the processor's integrated GPU leaves the game alone but is about 40 times slower.")),
                360.0,
                |ui| {
                    apply |= widgets::segmented(ui, "while-playing", &mut draft.reconstruct_while_playing, &places, true);
                },
            );
        }
        if crate::away::HERE {
            widgets::separator(ui);
            widgets::field(
                ui,
                tr("Improve 3D captures while you are away"),
                Some(tr("After five minutes without keyboard or mouse, plugged in and with no game running, finished captures train longer. It stops the moment you are back, and a capture changes only when the new version measures better. What you shared stays as it is until you update it.")),
                48.0,
                |ui| {
                    apply |= widgets::toggle(ui, "improve-away", &mut draft.improve_while_away);
                },
            );
        }
    });
    apply
}

fn osc_card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings) -> bool {
    let snap = cx.snap;
    let mut apply = false;
    let osc = &snap.osc;
    let osc_sub = if osc.enabled && !osc.advertising && !osc.receiving && osc.error.is_none() {
        tr("OSC unavailable").into()
    } else if osc.listening {
        if osc.advertising {
            tr!("Listening on port {port}, advertised through OSCQuery", port = osc.port.unwrap_or(0))
        } else {
            tr!("Listening on port {port}", port = osc.port.unwrap_or(0))
        }
    } else {
        osc.error.clone().unwrap_or_else(|| tr("Off").into())
    };
    section(ui, cx, index, icons::BROADCAST, tr("VRChat and OSC"), Some(&osc_sub), |ui| {
        widgets::field(
            ui,
            tr("Action Menu control"),
            Some(tr("Start and stop recording with N4N0 › Record in your avatar's Action Menu, and let N4N0 and its capture kit hear Orbiters (OSCQuery, works next to VRCFT and other OSC apps).")),
            48.0,
            |ui| {
                apply |= widgets::toggle(ui, "osc", &mut draft.osc.enabled);
            },
        );
        if !orbiters_core::here::HERE.vrchat_runs {
            if orbiters_core::here::camera_frames() {
                widgets::separator(ui);
                camera_rows(ui, draft, &mut apply);
            }
            return;
        }
        widgets::separator(ui);
        let routes = snap.osc_routes.routes.len();
        let about = if routes == 0 { tr("Send what one program says to another, or to your avatar, under other names and in other ranges.").to_string() } else { tr_n("{count} route on this computer", "{count} routes on this computer", routes as u64) };
        widgets::field(ui, tr("OSC routes"), Some(&about), 120.0, |ui| {
            if widgets::Button::new(tr("Open")).icon(icons::ARROW_RIGHT).size(widgets::Size::Sm).id_salt("osc-routes").show(ui).clicked() {
                super::automation::osc::open(ui.ctx());
            }
        });
        widgets::separator(ui);
        if orbiters_core::here::HERE.camera_frames {
            camera_rows(ui, draft, &mut apply);
            widgets::separator(ui);
        }
        let log_desc = snap.vrchat.world.log_file.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| {
            if snap.vrchat.log_found {
                tr("Found, waiting for VRChat").into()
            } else {
                tr("Not found on this machine").into()
            }
        });
        widgets::field(ui, tr("VRChat log"), Some(&log_desc), 120.0, |ui| {
            let (t, c) = if snap.vrchat.log_found { (tr("Read locally"), theme::OK) } else { ("–", theme::fg_4()) };
            let (r, _) = ui.allocate_exact_size(vec2(100.0, 20.0), Sense::hover());
            widgets::text(ui.painter(), r.right_center(), Align2::RIGHT_CENTER, &Txt::new(t, 12.0).color(c));
        });
    });
    apply
}

/// The VRChat and OSC card's rows about VRChat's stream camera.
fn camera_rows(ui: &mut Ui, draft: &mut Settings, apply: &mut bool) {
    widgets::field(
        ui,
        tr("Stream camera"),
        Some(tr("While recording, open VRChat's camera in Stream mode with Spout Stream on (the picture comes from it), then put it back.")),
        48.0,
        |ui| {
            *apply |= widgets::toggle(ui, "osc-camera", &mut draft.osc.drive_camera);
        },
    );
    widgets::separator(ui);
    let every = [SegOption::new(RigViews::Off, tr("Off")), SegOption::new(RigViews::Every2s, "2 s"), SegOption::new(RigViews::Every3s, "3 s"), SegOption::new(RigViews::Every5s, "5 s")];
    widgets::field(
        ui,
        tr("Six more views while recording"),
        Some(tr("This often, N4N0's camera rig takes six views around your camera (left, front, right, back, up, down) wherever it has not yet, so the reconstruction sees what you did not film. VRChat draws the world six more times for those moments; 3D pictures and scans take theirs all along.")),
        // As wide as its four small segments, so that the description keeps the row.
        180.0,
        |ui| {
            *apply |= widgets::segmented(ui, "rig-views", &mut draft.rig_views, &every, true);
        },
    );
    widgets::separator(ui);
    widgets::field(
        ui,
        tr("Camera dolly streams (experimental)"),
        Some(tr("VRC+: a 3D picture flies four cameras with VRChat's camera dolly, one left, one right and one above yours, all looking where yours does, and recordings also read the dolly's other streams. In VRChat, set Camera › Dolly › Streaming to Multi once.")),
        48.0,
        |ui| {
            *apply |= widgets::toggle(ui, "dolly-streams", &mut draft.dolly_streams);
        },
    );
}

/// What a session records besides the frames: parameters, voice, VRChat's sound, body tracking.
fn performance_card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings, mic: &mut MicTest) -> bool {
    let snap = cx.snap;
    let vr = &snap.steamvr;
    let mut apply = false;
    let perf_sub = match (&vr.calibration, vr.running) {
        (Some(c), _) => tr!("Calibrated: eyes at {height} m, hands {span} m apart", height = format!("{:.2}", c.head_height_m), span = format!("{:.2}", c.arm_span_m)),
        _ if snap.vrchat.running => tr("No T-pose needed in VRChat: it sends its head and hand poses").into(),
        (None, _) => tr("What a session records besides the frames").into(),
    };
    section(ui, cx, index, icons::PERSON_ARMS_SPREAD, tr("Performance"), Some(&perf_sub), |ui| {
        widgets::field(
            ui,
            tr("Face and avatar parameters"),
            Some(tr("Every parameter VRChat sends over OSC: face tracking from VRCFaceTracking, gestures, visemes, movement.")),
            48.0,
            |ui| {
                apply |= widgets::toggle(ui, "perf-parameters", &mut draft.osc.record_parameters);
            },
        );
        widgets::separator(ui);
        widgets::field(ui, tr("Your voice"), Some(tr("The microphone, for your avatar's visemes in Mixer.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "perf-mic", &mut draft.performance.record_mic);
        });
        if draft.performance.record_mic {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if source_chip(ui, "perf-mic-device", default_mic(), draft.performance.mic_device.is_empty()).clicked() {
                    draft.performance.mic_device.clear();
                    apply = true;
                }
                for m in &snap.mics {
                    if source_chip(ui, "perf-mic-device", &m.name, draft.performance.mic_device == m.id).clicked() {
                        draft.performance.mic_device = m.id.clone();
                        apply = true;
                    }
                }
            });
            ui.add_space(4.0);
            mic_test(ui, mic, &draft.performance.mic_device);
            ui.add_space(12.0);
        }
        widgets::separator(ui);
        widgets::field(
            ui,
            tr("VRChat sound"),
            Some(tr("What VRChat plays, world sounds and other players' voices; nothing else on the PC. Ask the people around you first.")),
            48.0,
            |ui| {
                apply |= widgets::toggle(ui, "perf-game", &mut draft.performance.record_game_audio);
            },
        );
        widgets::separator(ui);
        widgets::field(ui, tr("Body tracking"), Some(tr("Headset, controllers and trackers from SteamVR, full-body estimation included.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "perf-tracking", &mut draft.performance.record_tracking);
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Tracking rate"), Some(tr("Device poses recorded per second.")), 284.0, |ui| {
            apply |= widgets::slider(ui, "perf-rate", &mut draft.performance.tracking_rate_hz, 30.0..=120.0, 10.0, |v| format!("{v:.0} Hz"));
        });
    });
    apply
}

/// In the headset: the SteamVR tab, the watch, the coverage while recording, the walk boost.
fn headset_card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings) -> bool {
    let vr = &cx.snap.steamvr;
    let mut apply = false;
    section(ui, cx, index, icons::VIRTUAL_REALITY, tr(registry::CARD_HEADSET), Some(tr("What Orbiters adds to SteamVR while you play")), |ui| {
        let tab = match (vr.running, vr.overlay) {
            (true, true) => tr("Orbiters is in SteamVR's dashboard: your Home, without leaving VR."),
            (true, false) => tr("SteamVR is running; the tab appears in a moment."),
            (false, _) => tr("Orbiters as a tab in SteamVR's dashboard while SteamVR runs."),
        };
        widgets::field(ui, tr("SteamVR dashboard tab"), Some(tab), 48.0, |ui| {
            apply |= widgets::toggle(ui, "perf-overlay", &mut draft.steamvr_overlay);
        });
        widgets::separator(ui);
        widgets::field(
            ui,
            tr("Orbiters watch"),
            Some(tr("The N4N0 mark on a wrist in VR, shown as you turn the wrist to look at it. Point at it with the other hand and pull the trigger once: N4N0's menu opens before you (or on your avatar's N4N0 screen), used with your controllers' lasers while VRChat keeps them; pull again to close it. Grip it to move it. The Orbiters panel floats beside you from the SteamVR tab's Float button.")),
            48.0,
            |ui| {
                apply |= widgets::toggle(ui, "floating-watch", &mut draft.floating.watch);
            },
        );
        use crate::computer_screen as screen;
        if screen::OFFERED {
            widgets::separator(ui);
            widgets::field(ui, tr(screen::TITLE), Some(tr(screen::WHY)), 48.0, |ui| {
                apply |= widgets::toggle(ui, "floating-screen", &mut draft.floating.screen.button);
            });
        }
        if draft.floating.watch || (screen::OFFERED && draft.floating.screen.button) {
            widgets::separator(ui);
            use orbiters_core::settings::Hand;
            let wrists = [SegOption::new(Hand::Left, tr("Left wrist")), SegOption::new(Hand::Right, tr("Right wrist"))];
            widgets::field(ui, tr("Watch on"), None, 220.0, |ui| {
                apply |= widgets::segmented(ui, "floating-watch-hand", &mut draft.floating.watch_hand, &wrists, true);
            });
        }
        widgets::separator(ui);
        let hands = [SegOption::new(CoverageOverlay::Off, tr("Off")), SegOption::new(CoverageOverlay::LeftHand, tr("Left hand")), SegOption::new(CoverageOverlay::RightHand, tr("Right hand"))];
        widgets::field(
            ui,
            tr("Coverage while recording"),
            Some(tr("In VR, the camera path and what it has covered float above a controller while you record, as in the capture options of Photos & captures. SteamVR shows it in your headset only: never in VRChat's camera or the recording.")),
            300.0,
            |ui| {
                apply |= widgets::segmented(ui, "coverage-overlay", &mut draft.coverage_overlay, &hands, true);
            },
        );
        widgets::separator(ui);
        widgets::field(
            ui,
            tr("Walk boost"),
            Some(tr("In VR, your walking stick carries you further, so you walk faster in VRChat. Also in the SteamVR tab and N4N0's menu.")),
            48.0,
            |ui| {
                apply |= widgets::toggle(ui, "walk-boost", &mut draft.walk_boost.enabled);
            },
        );
        // Off in every new SteamVR session unless kept on (batch 1203): it is never found on by surprise.
        widgets::separator(ui);
        widgets::field(ui, tr("Keep Walk boost on next time"), Some(tr("Off: Walk boost turns itself off each time SteamVR starts, so you never find it on by surprise.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "walk-keep-on", &mut draft.walk_boost.keep_on);
        });
        if draft.walk_boost.enabled {
            widgets::separator(ui);
            let max = orbiters_core::settings::WalkBoostSettings::MAX_EXTRA * 100.0;
            widgets::field(ui, tr("Strength"), Some(tr("How much faster than VRChat's own walking.")), 284.0, |ui| {
                apply |= widgets::slider(ui, "walk-strength", &mut draft.walk_boost.strength, 0.0..=1.0, 0.05, |v| format!("+{:.0} %", v * max));
            });
            widgets::separator(ui);
            widgets::field(ui, tr("Through SteamVR's driver"), Some(tr("Use the driver for new steps. Distance already in the play space can still be lost when OVR Advanced Settings moves it or Orbiters closes.")), 48.0, |ui| {
                apply |= widgets::toggle(ui, "walk-through-driver", &mut draft.walk_boost.through_driver);
            });
        }
        let path = cx.snap.steamvr.walk_path;
        use crate::state::{WalkPath, WhyPlaySpace};
        if draft.walk_boost.enabled || matches!(path, Some(WalkPath::PlaySpace(WhyPlaySpace::OldDriver | WhyPlaySpace::WaitingForHeadset | WhyPlaySpace::WaitingForSetup | WhyPlaySpace::WaitingForPreview))) {
            if let Some(words) = path.and_then(crate::state::WalkPath::lesser_words) {
                widgets::separator(ui);
                widgets::field(ui, tr("Fast walk's lesser mode"), Some(tr(words)), 0.0, |_| {});
            }
        }
        widgets::separator(ui);
        widgets::field(ui, tr(registry::FLIGHT_RECORDER), Some(tr(registry::FLIGHT_RECORDER_ABOUT)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "flight-recorder", &mut draft.flight_recorder);
        });
    });
    apply
}

/// Advanced calibration (batch 1227 D round 3; owner, 2026-12-19: "normal usage requires no setup or calibration. Extra calibration can be
/// available in the settings for power users but that should be all"): every way a person checks or adjusts how Orbiters' tools sit on
/// VRChat's, in one card, each off or idle until asked for. Nothing here is needed: the tools place themselves.
fn calibration_card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings) -> bool {
    let mut apply = false;
    let snap = cx.snap;
    section(ui, cx, index, icons::CROSSHAIR_SIMPLE, tr(registry::CARD_CALIBRATION), Some(tr(registry::CARD_CALIBRATION_ABOUT)), |ui| {
        // The camera's own: with its tools on (Overlay & VR › Around the camera) and a headset to line them up in.
        if draft.orbit.camera_tiles && orbiters_core::here::camera_frames() && orbiters_core::here::HERE.vr_overlay {
            camera_line_up(ui, snap);
            widgets::separator(ui);
            widgets::field(ui, tr("Find the camera on screen"), Some(tr("Also looks for the camera's panel in what VRChat shows and moves the tiles onto it. Off by default: it can put them in the wrong place. It keeps nothing it sees.")), 48.0, |ui| {
                apply |= widgets::toggle(ui, "orbit-camera-pattern", &mut draft.orbit.camera_pattern);
            });
            widgets::separator(ui);
        }
        widgets::field(ui, tr(registry::CALIBRATION_CHECK), Some(tr(registry::CALIBRATION_CHECK_ABOUT)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "calibration-check", &mut draft.calibration_check);
        });
        if draft.calibration_check {
            widgets::field(ui, tr("Recording now"), Some(tr("Follow the card under your view in the headset. If SteamVR is not running, the check starts with it.")), 0.0, |_| {});
        } else if let Some(last) = snap.settings.calibration_check_last.clone() {
            let name = last.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            widgets::field(ui, tr("Last calibration check"), Some(&name), 0.0, |ui| {
                if Button::new(tr("Show in folder")).icon(icons::FOLDER_OPEN).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                    crate::pages::editor::files::reveal(&last).or_log("settings: show the calibration check's file"); // i18n: not shown (a log's line)
                }
            });
        }
        // Frame clock 2 (batch 1227): off by default, beside the check that measures it (one recording off, one on), shown where the
        // camera's tools are.
        if draft.orbit.camera_tiles && orbiters_core::here::camera_frames() && orbiters_core::here::HERE.vr_overlay {
            widgets::separator(ui);
            widgets::field(ui, tr(registry::FRAME_CLOCK), Some(tr(registry::FRAME_CLOCK_ABOUT)), 48.0, |ui| {
                apply |= widgets::toggle(ui, "orbit-camera-frame-clock", &mut draft.orbit.camera_frame_clock);
            });
        }
        // 3D picture timings (batch 1229 M): off by default, numbers for looking into how 3D pictures show, beside the check.
        widgets::separator(ui);
        widgets::field(ui, tr(registry::SPLAT_TIMINGS), Some(tr(registry::SPLAT_TIMINGS_ABOUT)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "3d-picture-timings", &mut draft.splat_timings);
        });
        if draft.splat_timings {
            widgets::field(ui, "3d-picture-timings.jsonl", None, 0.0, |ui| { // i18n: not shown (a file's name)
                if Button::new(tr("Show in folder")).icon(icons::FOLDER_OPEN).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                    // The file once its first ten seconds are written, its folder before.
                    let file = orbiters_core::paths::logs_dir().join("3d-picture-timings.jsonl");
                    let shown = if file.is_file() { file } else { orbiters_core::paths::logs_dir() };
                    crate::pages::editor::files::reveal(&shown).or_log("settings: show the 3D picture timings' file"); // i18n: not shown (a log's line)
                }
            });
        }
    });
    apply
}

fn storage_card(ui: &mut Ui, cx: &Cx, index: usize, ctx: &egui::Context, draft: &mut Settings, state: &mut State, asked: &mut Asked) -> bool {
    let st = &cx.snap.storage;
    let mut apply = false;
    let held = fill(&tr_n("{size} in {count} session", "{size} in {count} sessions", st.sessions as u64), &[("size", &format::bytes(st.used_bytes as f64))]);
    let storage_sub = match st.free_bytes {
        Some(f) => tr!("{held} · {size} free on the drive", held = held, size = format::bytes(f as f64)),
        None => held,
    };
    section(ui, cx, index, icons::HARD_DRIVE, tr("Storage"), Some(&storage_sub), |ui| {
        let used_gb = st.used_bytes as f64 / 1e9;
        let limit = draft.storage_limit_gb;
        let usage = if limit > 0.0 { (used_gb / limit).min(1.0) as f32 } else { 0.0 };
        ui.add_space(12.0);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        let p = ui.painter();
        widgets::text(p, row.left_center(), Align2::LEFT_CENTER, &Txt::new(tr("Library usage"), 12.0).color(theme::fg_3()));
        let lim = if limit > 0.0 { format!("{limit:.0} GB") } else { tr("unlimited").into() };
        widgets::text(p, row.right_center(), Align2::RIGHT_CENTER, &Txt::new(format!("{used_gb:.1} / {lim}"), 12.0).color(theme::fg_3()));
        ui.add_space(8.0);
        widgets::progress(ui, Id::unique("storage-usage"), usage, 10.0);
        ui.add_space(12.0);
        widgets::separator(ui);
        let can_go = if st.capture_bytes > 0 {
            fill(
                &tr_n(
                    "The capture files of {count} reconstructed capture take {size}: only reconstructing again needs them, its 3D view stays.",
                    "The capture files of {count} reconstructed captures take {size}: only reconstructing again needs them, their 3D views stay.",
                    st.capture_sessions as u64,
                ),
                &[("size", &format::bytes(st.capture_bytes as f64))],
            )
        } else {
            tr("What the captures and 3D pictures take, and deleting what they no longer need.").to_string()
        };
        widgets::field(ui, tr("Free up space"), Some(&can_go), 160.0, |ui| {
            if Button::new(tr("Free up space")).icon(icons::BROOM).size(Size::Sm).show(ui).clicked() {
                asked.free_space = true;
            }
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Storage limit"), Some(tr("Recording stops when the library reaches it (0 = no limit).")), 284.0, |ui| {
            let mut v = draft.storage_limit_gb as f32;
            if widgets::slider(ui, "limit", &mut v, 0.0..=2000.0, 10.0, |v| if v == 0.0 { tr("No limit").into() } else { format!("{v:.0} GB") }) {
                draft.storage_limit_gb = v as f64;
                apply = true;
            }
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Friends' and groups' pictures"), Some(tr("VRChat's pictures, kept on this computer so that they show at once. Past this, the ones seen longest ago go; signing out of VRChat removes them all.")), 284.0, |ui| {
            let mut v = draft.vrchat_pictures_mb as f32;
            if widgets::slider(ui, "vrchat-pictures", &mut v, 64.0..=2048.0, 64.0, |v| format!("{v:.0} MB")) {
                draft.vrchat_pictures_mb = v as u32;
                apply = true;
            }
        });
        widgets::separator(ui);
        if folder_field(ui, tr("Captures folder"), None, &draft.sessions_dir) {
            state.picker = Some((Folder::Sessions, pick(ctx, &draft.sessions_dir)));
        }
        widgets::separator(ui);
        if folder_field(ui, tr("Raw captures folder"), Some(tr("Where Mixer's capture simulator writes.")), &draft.raw_captures_dir) {
            state.picker = Some((Folder::Raw, pick(ctx, &draft.raw_captures_dir)));
        }
    });
    apply
}

/// Quick MP4 video recording settings (resolution, frame rate, quality, microphone, crop-to-guide, folder).
fn video_card(ui: &mut Ui, cx: &Cx, index: usize, ctx: &egui::Context, draft: &mut Settings, state: &mut State) -> bool {
    use orbiters_core::video::{VideoFps, VideoQuality, VideoResolution};
    let mut apply = false;
    section(ui, cx, index, icons::FILM_STRIP, tr("Video recording"), Some(tr("Quick MP4 video recording from VRChat's camera or desktop window.")), |ui| {
        if folder_field(ui, tr("Videos folder"), Some(tr("Where quick video recordings are saved.")), &draft.video.dir) {
            state.picker = Some((Folder::Videos, pick(ctx, &draft.video.dir)));
        }
        widgets::separator(ui);
        let res_opts = [
            SegOption::new(VideoResolution::Source, tr("Source")),
            SegOption::new(VideoResolution::P1080, "1080p"),
            SegOption::new(VideoResolution::P720, "720p"),
        ];
        let res_w = widgets::segmented_width(ui, &res_opts, true).max(200.0);
        widgets::field(ui, tr("Resolution"), Some(tr("Maximum video size. Source keeps the camera’s cropped resolution.")), res_w, |ui| {
            apply |= widgets::segmented(ui, "video-resolution", &mut draft.video.resolution, &res_opts, true);
        });
        widgets::separator(ui);
        let fps_opts = [
            SegOption::new(VideoFps::Source, tr("Source")),
            SegOption::new(VideoFps::Fps30, tr("30 fps")),
            SegOption::new(VideoFps::Fps60, tr("60 fps")),
        ];
        let fps_w = widgets::segmented_width(ui, &fps_opts, true).max(200.0);
        widgets::field(ui, tr("Frame rate"), Some(tr("Frames per second of recorded videos. Source follows the camera or window rate, up to 120 fps.")), fps_w, |ui| {
            apply |= widgets::segmented(ui, "video-fps", &mut draft.video.fps, &fps_opts, true);
        });
        widgets::separator(ui);
        let qual_opts = [
            SegOption::new(VideoQuality::Compact, tr("Compact")),
            SegOption::new(VideoQuality::Balanced, tr("Balanced")),
            SegOption::new(VideoQuality::High, tr("High")),
        ];
        let qual_w = widgets::segmented_width(ui, &qual_opts, true).max(220.0);
        widgets::field(ui, tr("Quality"), Some(tr("Higher quality looks sharper and makes larger files.")), qual_w, |ui| {
            apply |= widgets::segmented(ui, "video-quality", &mut draft.video.quality, &qual_opts, true);
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Record microphone"), Some(tr("Your microphone, as a second sound track beside VRChat's. Most players play only VRChat's sound; a video editor shows both.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "video-mic", &mut draft.video.microphone);
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Crop video to guide"), Some(tr("When a framing guide is active, crop the recorded video to it instead of keeping the full frame.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "video-crop", &mut draft.video.crop_to_guide);
        });
        widgets::separator(ui);
        widgets::field(ui, tr("N4N0's menus in 1st person videos"), Some(tr("Keep N4N0's menus and panels in a 1st person video. Off: VRChat alone.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "video-first-person-menus", &mut draft.video.first_person_menus);
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Show record button in overlay"), Some(tr("A record button above N4N0's pages, beside its status, starts and stops a 1st person video.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "video-overlay-record", &mut draft.video.overlay_record_button);
        });
    });
    apply
}

/// The door to Home's page that tells the Orbiters team; the kind pressed.
fn feedback_card(ui: &mut Ui, cx: &Cx, index: usize) -> Option<orbiters_core::feedback::Kind> {
    use orbiters_core::feedback::Kind;
    let mut pressed = None;
    section(ui, cx, index, icons::CHAT_TEARDROP_TEXT, tr(registry::CARD_FEEDBACK), None, |ui| {
        let problem = Button::new(tr("Report a problem")).icon(icons::BUG).size(Size::Sm);
        let idea = Button::new(tr("Send an idea")).icon(icons::LIGHTBULB).size(Size::Sm);
        // Beside the words where there is room for both, else under each other.
        let (a, b) = (problem.desired_width(ui), idea.desired_width(ui));
        let beside = ui.available_width() >= a + b + 8.0 + 24.0 + 200.0;
        widgets::field(ui, tr("Tell the Orbiters team"), Some(tr("An idea, a problem with the app, or anything else you want to say")), if beside { a + b + 8.0 } else { a.max(b) }, |ui| {
            let rect = ui.max_rect();
            let (at_a, at_b) = if beside {
                (pos2(rect.left(), rect.center().y - 16.0), pos2(rect.left() + a + 8.0, rect.center().y - 16.0))
            } else {
                (pos2(rect.right() - a, rect.center().y - 34.0), pos2(rect.right() - b, rect.center().y + 2.0))
            };
            if problem.show_at(ui, Rect::from_min_size(at_a, vec2(a, 32.0))).clicked() {
                pressed = Some(Kind::Problem);
            }
            if idea.show_at(ui, Rect::from_min_size(at_b, vec2(b, 32.0))).clicked() {
                pressed = Some(Kind::Idea);
            }
        });
    });
    pressed
}

/// What N4N0 shares of how VRChat runs, and of how the app is used.
fn privacy_card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings) -> bool {
    let mut apply = false;
    section(ui, cx, index, icons::SHIELD_CHECK, tr(registry::CARD_PRIVACY), Some(tr("What leaves this computer, and only when it is on")), |ui| {
        if orbiters_core::here::HERE.steam_vr {
            widgets::field(
                ui,
                tr("Share my frame rate per world"),
                Some(tr("In VR, a summary a minute: the world, your FPS, your avatar, how many people were there and the names of their avatars, never who they are, plus your graphics card, processor and headset. It shows which worlds run well on the Map explorer.")),
                48.0,
                |ui| {
                    apply |= widgets::toggle(ui, "world-performance", &mut draft.world_performance);
                },
            );
            widgets::separator(ui);
        }
        widgets::field(
            ui,
            tr("Beta usage statistics"),
            Some(tr("Counts which pages and buttons of Orbiters - N4N0 you use, in what order and when, and every few seconds how much processor, graphics card and memory the app, VRChat and the whole computer use, VRChat's frame rate in VR, and the basic hardware (processor and graphics card models, memory size, headset and its refresh rate). When you are signed in, it is linked to your Orbiters account and deleted with it. Only the Orbiters team sees it, to make the app easier and lighter; it is never shared publicly. Never what you type or say, pictures, links, worlds or people. Turned off, nothing more is counted and what was waiting to be sent is deleted.")),
            48.0,
            |ui| {
                apply |= widgets::toggle(ui, "usage-statistics", &mut draft.usage.enabled);
            },
        );
        widgets::separator(ui);
        widgets::field(ui, tr(crate::pages::diagnostics_notice::SETTING), Some(tr(crate::pages::diagnostics_notice::DETAIL)), 48.0, |ui| {
            if widgets::toggle(ui, "diagnostics-reports", &mut draft.diagnostics.enabled) {
                // A choice made here is an answer to the notice.
                draft.diagnostics.told = true;
                apply = true;
            }
        });
    });
    apply
}

fn interface_card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings) -> bool {
    let mut apply = false;
    section(ui, cx, index, icons::SPARKLE, tr("Interface"), None, |ui| {
        widgets::field(ui, tr("Reduce motion"), Some(tr("Calmer transitions and a still background.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "reduce-motion", &mut draft.reduce_motion);
        });
        // Minimised for long while VRChat runs, the window closes to the tray after a countdown (window_rest).
        if orbiters_core::here::HERE.vrchat_runs && orbiters_core::here::HERE.tray {
            widgets::separator(ui);
            widgets::field(ui, crate::window_rest::setting_label(), Some(crate::window_rest::setting_hint()), 48.0, |ui| {
                apply |= widgets::toggle(ui, "close-minimized-window", &mut draft.close_minimized_window);
            });
        }
        if let Some(gpu) = cx.gpu.map(|g| &g.adapter).filter(|a| a.choice) {
            widgets::separator(ui);
            let gpus = [
                SegOption::new(WindowGpu::IntegratedGpu, tr("Integrated GPU")).hint(tr("The processor's GPU draws; the graphics card copies each frame to show it")),
                SegOption::new(WindowGpu::GraphicsCard, tr("Graphics card")).hint(tr("Costs a game less than copying the frames from the integrated GPU")),
            ];
            let now = if (draft.window_gpu == WindowGpu::IntegratedGpu) == gpu.integrated {
                tr!("Now on the {name}.", name = gpu.name)
            } else {
                tr!("On the {name} until the window opens again.", name = gpu.name)
            };
            let note = tr!("The graphics card draws the window for less than it costs to copy it there from the integrated GPU. {now}", now = now);
            widgets::field(ui, tr("Window graphics"), Some(&note), 260.0, |ui| {
                apply |= widgets::segmented(ui, "window-gpu", &mut draft.window_gpu, &gpus, true);
            });
            if !gpu.integrated {
                widgets::separator(ui);
                let views = [SegOption::new(ViewGpu::WhilePlaying, tr("While VRChat runs")), SegOption::new(ViewGpu::Always, tr("Always")), SegOption::new(ViewGpu::Never, tr("Never"))];
                let note = tr("The 3D view's splats draw on the integrated GPU and only their pictures reach the graphics card: orbiting costs a game little, at about half the frame rate.");
                widgets::field(ui, tr("3D view on the integrated GPU"), Some(note), 340.0, |ui| {
                    apply |= widgets::segmented(ui, "view-gpu", &mut draft.view_gpu, &views, true);
                });
            }
        }
    });
    apply
}

fn start_card(ui: &mut Ui, cx: &Cx, index: usize, state: &mut State, ctx: &egui::Context) {
    let snap = cx.snap;
    let vrchat_here = orbiters_core::osc::VRCHAT_RUNS_HERE;
    // Each a whole sentence: the tray is called otherwise on a Mac.
    let start_sub = if cfg!(target_os = "macos") { tr("Orbiters - N4N0 opening on its own, in the menu bar") } else { tr("Orbiters - N4N0 opening on its own, in the tray") };
    section(ui, cx, index, icons::POWER, tr("Start"), Some(start_sub), |ui| {
        let mut windows = state.windows_start.unwrap_or(false);
        let (start_label, start_note) = if vrchat_here {
            (tr("Start with Windows"), tr("Waits in the tray, ready when VRChat starts."))
        } else {
            (tr("Start at login"), tr("Waits in the menu bar, ready to talk with VRChat on your network."))
        };
        widgets::field(ui, start_label, Some(start_note), 48.0, |ui| {
            if widgets::toggle(ui, "start-windows", &mut windows) && state.windows_job.is_none() {
                state.windows_start = Some(windows);
                state.windows_job = Some(Job::spawn(ctx, move || crate::startup::set_start_with_windows(windows).map_err(|e| e.to_string())));
            }
        });
        if !orbiters_core::here::HERE.steam_vr {
            if crate::vr_start::HERE {
                widgets::separator(ui);
                super::launcher::vr_start::settings_list(ui, cx);
            }
            return;
        }
        widgets::separator(ui);
        let startup = &snap.settings.startup;
        let mut steamvr = state.steamvr_shown.unwrap_or(startup.steamvr);
        let note = match (startup.steamvr_pending && state.steamvr_job.is_none(), startup.steamvr) {
            (true, true) => tr("SteamVR is not running: it is told at its next start, while Orbiters - N4N0 runs."),
            (true, false) => tr("SteamVR is not running: it stops at its next start, while Orbiters - N4N0 runs."),
            _ => tr("Opens when SteamVR starts, in its dashboard (SteamVR lists it with its startup overlay apps)."),
        };
        widgets::field(ui, tr("Start with SteamVR"), Some(note), 48.0, |ui| {
            if widgets::toggle(ui, "start-steamvr", &mut steamvr) && state.steamvr_job.is_none() {
                state.steamvr_shown = Some(steamvr);
                state.steamvr_job = Some((steamvr, Job::spawn(ctx, move || crate::startup::set_start_with_steamvr(steamvr))));
            }
        });
        // The favourite headset and the programs that start with VRChat: Home's row under the Play buttons, as a list.
        widgets::separator(ui);
        super::launcher::vr_start::settings_list(ui, cx);
    });
}

fn about_card(ui: &mut Ui, cx: &Cx, index: usize, draft: &mut Settings, state: &mut State, asked: &mut Asked) -> bool {
    let snap = cx.snap;
    let mut apply = false;
    section(ui, cx, index, icons::INFO, tr("About"), None, |ui| {
        ui.add_space(8.0);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
        let lr = Rect::from_min_size(pos2(row.left(), row.center().y - 21.0), orbiters_ui::n4n0_logo::size_for_width(48.0));
        orbiters_ui::n4n0_logo::paint(ui.painter(), lr, theme::mark());
        let x = lr.right() + 16.0;
        let p = ui.painter();
        widgets::text(p, pos2(x, row.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(format!("Orbiters - N4N0 {}", snap.version), 15.0).weight(weight::SEMIBOLD));
        widgets::text_truncated(
            p,
            pos2(x, row.center().y + 10.0),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Copyright © 2026 Enzo DUTRA / blackorbit. Free to use; see the licence for what is allowed."), 12.5).color(theme::fg_3()),
            row.width() - (x - row.left()) - 240.0,
        );
        if let Some(err) = &snap.worker.error {
            widgets::text_truncated(p, pos2(x, row.center().y + 28.0), Align2::LEFT_CENTER, &Txt::new(err, 12.0).color(theme::DANGER), row.width() - 300.0);
        }
        let mut bu = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(egui::Align::Center)));
        bu.spacing_mut().item_spacing = vec2(8.0, 0.0);
        if cx.windowed && Button::new(tr("Quit")).icon(icons::SIGN_OUT).variant(Variant::Danger).size(Size::Sm).confirm(&mut bu) {
            asked.quit = true;
        }
        if Button::new(tr("Worker log")).icon(icons::SCROLL).size(Size::Sm).show(&mut bu).clicked() {
            asked.want_log = true;
        }
        widgets::separator(ui);
        updates(ui, cx.ctl, snap);
        blocked_parts(ui, snap);
        apply |= channel_row(ui, cx.ctl, snap, draft);
        widgets::separator(ui);
        let note = if draft.development {
            tr("On: the Orbiters server running on this computer, its account and its builds of Orbiters - N4N0 as updates.")
        } else {
            tr("For testing development builds: the Orbiters server running on this computer instead of orbiters.cc, with its own account and updates.")
        };
        widgets::field(ui, tr("Development environment"), Some(note), 48.0, |ui| {
            apply |= widgets::toggle(ui, "development", &mut draft.development);
        });
        // Pre-release testing: the newest nightly, also while orbiters.cc holds other installs on an older one.
        let nightly = draft.update_channel.as_deref().unwrap_or(&snap.update.channel) != orbiters_update::STABLE;
        if snap.update.enabled && (nightly || draft.every_nightly) {
            widgets::separator(ui);
            let note = if draft.every_nightly {
                tr("On: each nightly as soon as it is published, also those not yet offered to everyone.")
            } else {
                tr("Pre-release testing: each nightly as soon as it is published, also those not yet offered to everyone.")
            };
            widgets::field(ui, tr("Get every nightly"), Some(note), 48.0, |ui| {
                apply |= widgets::toggle(ui, "every-nightly", &mut draft.every_nightly);
            });
        }
        // Batch 1203 A: Windows' uninstaller from here, with the sign-outs only the app can do first; a Mac's data.
        if cfg!(any(windows, target_os = "macos")) {
            widgets::separator(ui);
            super::uninstall_offer::row(ui, cx.ctl, snap, &mut state.uninstall);
        }
        if state.log_open {
            // The worker's last lines; older ones a press of Show more away, in the page's one scroll.
            let lines = cx.ctl.worker_log().unwrap_or_default();
            state.worker_shown = state.worker_shown.max(WORKER_LINES);
            if lines.len() > state.worker_shown {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                let mut bu = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(egui::Align::Center)));
                let more = tr!("Show more ({count} more)", count = lines.len() - state.worker_shown);
                if Button::new(&more).variant(Variant::Ghost).size(Size::Sm).id_salt("worker-log-more").show(&mut bu).clicked() {
                    state.worker_shown += 100;
                }
                ui.add_space(6.0);
            }
            let k = anim::spring_from(ui.ctx(), Id::unique("worker-log-open"), [0.0], [1.0], Spring::SOFT)[0].clamp(0.0, 1.0);
            let text = if lines.is_empty() { tr("No output yet.").to_string() } else { lines[lines.len().saturating_sub(state.worker_shown)..].join("\n") };
            let w = ui.available_width();
            let g = ui.painter().layout_job(Txt::new(text, 11.0).mono().color(theme::fg_2()).line_height(17.0).job(w - 24.0));
            let (r, _) = ui.allocate_exact_size(vec2(w, (g.size().y + 24.0) * k), Sense::hover());
            ui.painter().rect_filled(r, theme::radius(12.0), theme::ink_900());
            let clip = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
            clip.galley(r.min + vec2(12.0, 12.0), g, theme::fg_2());
            ui.add_space(12.0);
        }
    });
    apply
}

/// The worker log's last lines shown at first under About.
const WORKER_LINES: usize = 40;

/// The parts of the app Windows would not start (production 12-14, os 4551: Smart App Control or a policy), what goes
/// without each and what can be done, under the update's row as its own blocked setup is (`controller::update`).
fn blocked_parts(ui: &mut Ui, snap: &Snapshot) {
    let parts = &snap.update.blocked_parts;
    if parts.is_empty() {
        return;
    }
    let mut text = String::from(tr("Smart App Control, or a policy of this computer, lets only programs it recognizes run, and it stopped these parts of Orbiters - N4N0:"));
    for part in parts {
        text.push_str("\n• ");
        text.push_str(&part.means());
    }
    text.push('\n');
    text.push_str(tr("Everything else works. Whoever manages this computer can allow these programs; Orbiters - N4N0 tries them again now and then, and at each start."));
    widgets::field(ui, tr("Blocked by Windows"), Some(&text), 0.0, |_| {});
}

/// A calm non-interactive pill with a live spinner for immediate busy feedback on Settings › About update actions.
fn update_busy_pill(ui: &mut Ui, label: &str) {
    let txt = Txt::new(label, 12.5).weight(weight::SEMIBOLD).color(theme::accent());
    let w = (widgets::text_size(ui, &txt).x + 36.0).ceil();
    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, theme::radius(15.0), theme::alpha(theme::accent(), 0.14));
    orbiters_ui::feedback::spinner(p, pos2(r.left() + 14.0, r.center().y), 5.0, 1.8, theme::accent());
    widgets::text(p, pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &txt);
}

/// Updates of an installed app: where they stand, and the button that moves them on (controller/update.rs).
fn updates(ui: &mut Ui, ctl: &Ctl, snap: &Snapshot) {
    use crate::update_pending::{self, PendingUpdate};
    let u = &snap.update;
    if !u.enabled {
        let why = if orbiters_core::here::LINUX {
            tr("Orbiters - N4N0 does not update itself on Linux yet.")
        } else {
            tr("This copy was not installed by Orbiters - N4N0's setup: it does not update itself.")
        };
        widgets::field(ui, tr("Updates"), Some(why), 0.0, |_| {});
        whats_new_row(ui);
        return;
    }
    let ctx = ui.ctx().clone();
    let pending = update_pending::effective(&ctx, u);
    let busy = snap.busy_with();
    let restarting = match (&u.state, &pending) {
        (UpdateState::Restarting { version, .. }, _) | (_, Some(PendingUpdate::Restarting { version, .. })) => Some(version.as_str()),
        _ => None,
    };
    let deferring = u.restart_when_idle || matches!(pending, Some(PendingUpdate::Deferring { .. }));
    let checking_now = matches!(u.state, UpdateState::Checking) || matches!(pending, Some(PendingUpdate::Checking { .. } | PendingUpdate::InstallingStable { .. }));
    let text = if let Some(version) = restarting {
        tr!("Starting update {version}… Orbiters - N4N0 will restart shortly.", version = version)
    } else if checking_now {
        tr("Looking for a newer version…").into()
    } else {
        match &u.state {
            UpdateState::Idle => match u.checked {
                Some(at) => tr!("Up to date (looked {time}).", time = super::local_time_unix(at)),
                None => tr("Orbiters - N4N0 looks for a newer version shortly after it starts, then every few hours.").into(),
            },
            UpdateState::Checking => tr("Looking for a newer version…").into(),
            UpdateState::Downloading { version, fraction } => tr!("Downloading version {version}: {percent} %", version = version, percent = format!("{:.0}", fraction * 100.0)),
            // Windows refused to run its setup (production 12-13, os 4551): what that means and what can be done.
            UpdateState::Ready { version, blocked: true, .. } => tr!(
                "Windows blocked the setup of version {version}: Smart App Control, or a policy of this computer, lets only programs it recognizes run. Orbiters - N4N0 stays on this version. Restart to update tries again; a setup downloaded from orbiters.cc can be blocked the same way. Whoever manages this computer can allow it.",
                version = version
            ),
            UpdateState::Ready { version, .. } if deferring => {
                tr!("Version {version} is ready. Orbiters - N4N0 restarts to install it once {work} ends.", version = version, work = tr(busy.unwrap_or(mark("the running work"))))
            }
            UpdateState::Ready { version, .. } => match busy {
                Some(work) => tr!("Version {version} is ready. Restarting now would stop {work}: it can wait for it to end.", version = version, work = tr(work)),
                None => tr!("Version {version} is ready: a restart installs it, and Orbiters - N4N0 opens again.", version = version),
            },
            UpdateState::Restarting { version, .. } => tr!("Starting update {version}… Orbiters - N4N0 will restart shortly.", version = version),
            UpdateState::Failed { message } => message.clone(),
        }
    };
    let hint = busy.map(|work| tr!("Restarts once {work} ends", work = tr(work))).unwrap_or_default();
    widgets::field(ui, tr("Updates"), Some(&text), 300.0, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        if restarting.is_some() {
            update_busy_pill(ui, tr("Starting update…"));
            return;
        }
        if checking_now {
            update_busy_pill(ui, tr("Checking…"));
            return;
        }
        match &u.state {
            UpdateState::Ready { version, .. } if deferring => {
                if Button::new(tr("Restart now")).variant(Variant::Danger).size(Size::Sm).confirm(ui) {
                    update_pending::begin_restart(&ctx, version);
                    ctl.updates(UpdateAction::Restart { now: true });
                }
                if Button::new(tr("Not after all")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                    update_pending::clear(&ctx);
                    ctl.updates(UpdateAction::CancelRestart);
                }
            }
            UpdateState::Ready { version, .. } => {
                let label = if busy.is_some() { tr("Restart when done") } else { tr("Restart to update") };
                let mut button = Button::new(label).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Primary).size(Size::Sm);
                if busy.is_some() {
                    button = button.hint(&hint);
                }
                if button.show(ui).clicked() {
                    if busy.is_some() {
                        update_pending::begin_defer(&ctx, version);
                    } else {
                        update_pending::begin_restart(&ctx, version);
                    }
                    ctl.updates(UpdateAction::Restart { now: false });
                }
            }
            UpdateState::Downloading { .. } => {
                if Button::new(tr("Stop")).icon(icons::X).size(Size::Sm).id_salt("update-stop").show(ui).clicked() {
                    ctl.stop_download(crate::controller::downloads::UPDATE);
                }
            }
            UpdateState::Checking | UpdateState::Restarting { .. } => {
                Button::new(tr("Look now")).size(Size::Sm).enabled(false).show(ui);
            }
            UpdateState::Idle | UpdateState::Failed { .. } => {
                if Button::new(tr("Look now")).size(Size::Sm).show(ui).clicked() {
                    update_pending::begin_check(&ctx, u.checked);
                    ctl.updates(UpdateAction::Check);
                }
            }
        }
    });
    // The downloaded update's notes (batch 1216 [7]): their first lines in Markdown, all of them in What's new.
    if let UpdateState::Ready { version, notes, .. } | UpdateState::Restarting { version, notes, .. } = &u.state {
        let text = orbiters_update::notes_in(notes, orbiters_i18n::language().tag());
        if !text.is_empty() {
            ui.add_space(6.0);
            let shown = orbiters_ui::markdown::show(ui, text, &orbiters_ui::markdown::Look::quiet(), Some(NOTES_PREVIEW));
            if let Some(url) = shown.clicked {
                if let Err(e) = crate::controller::open_url(&url) {
                    log_warn!("settings: {e}", e = e);
                }
            }
            ui.add_space(6.0);
            if shown.cut {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                let mut bu = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(egui::Align::Center)));
                let read = Button::new(tr("Read all notes")).variant(Variant::Ghost).size(Size::Sm).id_salt("update-notes-all").show(&mut bu);
                if read.clicked() {
                    let notes = Some(crate::release_notes::Kept { version: version.clone(), released: String::new(), notes: notes.clone() });
                    super::whats_new::request(ui.ctx(), super::whats_new::Request { origin: Some(read.rect), notes });
                }
            }
            ui.add_space(6.0);
        }
    }
    whats_new_row(ui);
}

/// What's new in the version that runs, any time (batch 1216 [6]), once its notes are on this computer: a copy that does not
/// update itself too (they were kept by an installed one, or this one met its version on the feed).
fn whats_new_row(ui: &mut Ui) {
    let running = crate::release_notes::running();
    if super::whats_new::has_notes(ui.ctx(), &running) {
        widgets::separator(ui);
        let note = tr!("The changes in version {version}, and in the versions before it kept on this computer.", version = running);
        widgets::field(ui, tr("What's new"), Some(&note), 140.0, |ui| {
            let read = Button::new(tr("Read the notes")).size(Size::Sm).id_salt("whats-new-read").show(ui);
            if read.clicked() {
                super::whats_new::request(ui.ctx(), super::whats_new::Request { origin: Some(read.rect), notes: None });
            }
        });
    }
}

/// The blocks (paragraphs, list items) of an update's notes shown under Updates before "Read all notes".
const NOTES_PREVIEW: usize = 3;

/// The update channel (CHANNELS.md, batch 1203): Nightly or Stable, applied at once with a look. On Stable with a build
/// newer than the latest stable release, the choice between waiting for Stable to catch up (nothing to do) and
/// installing the latest Stable now, or why that cannot be.
fn channel_row(ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, draft: &mut Settings) -> bool {
    use orbiters_update::channels::NIGHTLY;
    use orbiters_update::STABLE;
    let u = &snap.update;
    if !u.enabled {
        return false;
    }
    let mut channel: &str = draft.update_channel.as_deref().filter(|c| orbiters_update::channels::is_channel(c)).unwrap_or(&u.channel);
    channel = if channel == STABLE { STABLE } else { NIGHTLY };
    let mut picked = channel;
    let about = if channel == NIGHTLY { tr("New builds as they are made: may have rough edges.") } else { tr("Tested releases, less often.") };
    let about = if u.chosen || draft.update_channel.is_some() { about.to_string() } else { tr!("{about} (the default for now)", about = about) };
    let options = [widgets::SegOption::new(NIGHTLY, tr("Nightly")), widgets::SegOption::new(STABLE, tr("Stable"))];
    let width = widgets::segmented_width(ui, &options, true);
    widgets::separator(ui);
    widgets::field(ui, tr("Update channel"), Some(&about), width, |ui| {
        widgets::segmented(ui, "update-channel", &mut picked, &options, true);
    });
    let changed = picked != channel;
    if changed {
        draft.update_channel = Some(picked.to_string());
    }
    if channel == STABLE && !changed {
        if let Some(stable) = &u.stable_behind {
            let older_ready = matches!(&u.state, UpdateState::Ready { older: true, .. } | UpdateState::Restarting { older: true, .. });
            let stable_busy = matches!(u.state, UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Restarting { .. })
                || matches!(crate::update_pending::effective(ui.ctx(), u), Some(crate::update_pending::PendingUpdate::InstallingStable { .. } | crate::update_pending::PendingUpdate::Restarting { .. }));
            let text = match &u.stable_refused {
                Some(why) => why.clone(),
                None => tr!(
                    "This build ({version}) is newer than Stable ({stable}): it stays until Stable catches up, or Stable {stable} can be installed now in its place.",
                    version = snap.version,
                    stable = stable
                ),
            };
            widgets::field(ui, tr("Stable"), Some(&text), 200.0, |ui| {
                if u.stable_refused.is_none() && !older_ready {
                    let label = tr!("Install Stable {stable} now", stable = stable);
                    if Button::new(&label).size(Size::Sm).enabled(!stable_busy).confirm(ui) {
                        crate::update_pending::begin_install_stable(ui.ctx());
                        ctl.updates(UpdateAction::InstallStable);
                    }
                }
            });
        }
    }
    changed
}

fn pick(ctx: &egui::Context, current: &std::path::Path) -> Job<Option<PathBuf>> {
    let start = current.to_path_buf();
    Job::spawn(ctx, move || rfd::FileDialog::new().set_directory(&start).pick_folder())
}

/// The Orbiters account the Unity tools share: who is signed in, or the browser sign-in under way.
fn account(ui: &mut Ui, cx: &Cx, confirm_sign_out: &mut bool) {
    let status = &cx.snap.account;
    // The states that are about this computer's own server say so after a dot.
    let (sub, on_server) = match &status.state {
        AccountState::SignedIn { username } => (tr!("Signed in as {username}", username = username), true),
        AccountState::Checking { username: Some(username) } => (tr!("Checking {username}…", username = username), false),
        AccountState::Checking { username: None } => (tr("Checking your sign-in…").to_string(), false),
        AccountState::Offline { username: Some(username) } => (tr!("Signed in as {username} · Orbiters could not be reached", username = username), false),
        AccountState::Offline { username: None } => (tr("Signed in as you · Orbiters could not be reached").to_string(), false),
        AccountState::Expired { .. } => (tr("Your sign-in expired").to_string(), false),
        AccountState::SigningIn => (tr("Finish in your browser").to_string(), true),
        AccountState::SignedOut | AccountState::Unknown => (tr("Not signed in").to_string(), true),
    };
    let sub = if on_server && status.development { tr!("{status} · development server", status = sub) } else { sub };
    if !matches!(status.state, AccountState::SignedIn { .. } | AccountState::Offline { .. } | AccountState::Checking { .. }) {
        *confirm_sign_out = false;
    }
    section(ui, cx, 1, icons::USER_CIRCLE, tr("Orbiters account"), Some(&sub), |ui| {
        match &status.state {
            AccountState::SigningIn => {
                let desc = tr("The Orbiters page opened in your browser: sign in there if it asks, then click Connect. Nothing to type here.");
                widgets::field(ui, tr("Connect in your browser"), Some(desc), 240.0, |ui| {
                    if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                        cx.ctl.cancel_sign_in();
                    }
                    ui.add_space(8.0);
                    if Button::new(tr("Open again")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                        cx.ctl.reopen_sign_in();
                    }
                });
            }
            AccountState::SignedOut | AccountState::Expired { .. } | AccountState::Unknown => {
                let desc = tr("One sign-in for Orbiters - N4N0 and your Unity tools: MCB, My Avatar, ReFit and the Logger. Uploads to the Map explorer use it.");
                widgets::field(ui, tr("Sign in"), Some(desc), 200.0, |ui| {
                    // The Orbiters sign-in opens the browser: said by its words and its mark (b1203, sign_in_words.rs).
                    if Button::new(tr(super::sign_in_words::SIGN_IN_ORBITERS)).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Primary).size(Size::Sm).hint(tr(super::sign_in_words::IN_BROWSER)).show(ui).clicked() {
                        cx.ctl.sign_in();
                    }
                });
            }
            _ => {
                let desc = tr("The account MCB, My Avatar and your other Orbiters tools use: signing in or out in one of them does it here too.");
                widgets::field(ui, tr("Shared with your Unity tools"), Some(desc), 300.0, |ui| {
                    if *confirm_sign_out {
                        if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                            *confirm_sign_out = false;
                        }
                        ui.add_space(8.0);
                        if Button::new(tr("Sign out of every tool")).icon(icons::SIGN_OUT).variant(Variant::Danger).size(Size::Sm).confirm(ui) {
                            *confirm_sign_out = false;
                            cx.ctl.sign_out();
                        }
                    } else if Button::new(tr("Sign out")).icon(icons::SIGN_OUT).variant(Variant::Secondary).size(Size::Sm).confirm(ui) {
                        *confirm_sign_out = true;
                    }
                });
            }
        }
        explorer(ui, cx);
        if let Some(error) = &status.error {
            ui.add_space(4.0);
            let g = ui.painter().layout_job(Txt::new(error, 12.0).color(theme::DANGER).job(ui.available_width()));
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, theme::DANGER);
            ui.add_space(8.0);
        }
    });
}

/// Explorer points (REQUEST13), small, under the account: where the member stands (points, title, what the next title
/// takes, a thin line of the way to it), and the switch for the notice in worlds with no public 3D picture yet.
fn explorer(ui: &mut Ui, cx: &Cx) {
    use crate::controller::explorer as ex;
    let signed_in = matches!(cx.snap.account.state, AccountState::SignedIn { .. } | AccountState::Offline { username: Some(_) });
    if signed_in {
        widgets::separator(ui);
        let desc = match cx.snap.explorer.points.as_ref() {
            Some(points) => ex::standing_words(points),
            None => tr("Shown once Orbiters has said them").to_string(),
        };
        let title = cx.snap.explorer.points.as_ref().and_then(|p| p.title.as_ref()).map(ex::title_name);
        widgets::field(ui, tr(ex::EXPLORER_POINTS), Some(&desc), 160.0, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(160.0, 24.0), Sense::hover());
            let p = ui.painter();
            if let Some(title) = title.as_ref() {
                widgets::text(p, pos2(r.right(), r.top() + 4.0), Align2::RIGHT_CENTER, &Txt::new(title, 12.5).weight(weight::SEMIBOLD).color(theme::accent()));
            }
            if let Some(points) = cx.snap.explorer.points.as_ref() {
                let track = Rect::from_min_max(pos2(r.left(), r.bottom() - 5.0), pos2(r.right(), r.bottom() - 1.0));
                p.rect_filled(track, theme::radius(2.0), theme::white(0.10));
                p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * points.progress(), track.height())), theme::radius(2.0), theme::accent());
            }
        });
    }
    widgets::separator(ui);
    let mut on = cx.snap.settings.explorer.world_notices;
    widgets::field(ui, tr(ex::NOTICES_SWITCH), Some(tr(ex::NOTICES_SWITCH_WHY)), 48.0, |ui| {
        if widgets::toggle(ui, "explorer-world-notices", &mut on) {
            cx.ctl.patch_settings(serde_json::json!({ "explorer": { "world_notices": on } }));
        }
    });
    widgets::separator(ui);
    let mut on = cx.snap.settings.explorer.capture_offers;
    widgets::field(ui, tr(ex::OFFERS_SWITCH), Some(tr(ex::OFFERS_SWITCH_WHY)), 48.0, |ui| {
        if widgets::toggle(ui, "explorer-capture-offers", &mut on) {
            cx.ctl.patch_settings(serde_json::json!({ "explorer": { "capture_offers": on } }));
        }
    });
}

/// Secrets are transient UI state, never part of Settings or the snapshot.
#[derive(Default)]
struct VrchatForm {
    username: String,
    password: String,
    code: String,
    method: Option<orbiters_core::vrchat_api::TwoFactor>,
    /// The password shown as typed (its eye).
    show_password: bool,
    pending: bool,
    pending_revision: u64,
    saw_busy: bool,
    picture: Option<(String, u64, egui::TextureHandle)>,
}

impl State {
    /// Synthetic offline data for the screenshot runner; never uses the person's account or credential store.
    pub(crate) fn stage_vrchat(&mut self, entering: bool) {
        if entering {
            self.vrchat.username = "DesktopTester".into();
            self.vrchat.password = "screenshot-only".into();
        }
    }
}

fn vrchat_pressed(response: egui::Response) -> bool {
    // Never a held key's repeats: some of these sign out, or remove a session.
    response.enabled() && (widgets::activated_fresh(&response) || (response.is_pointer_button_down_on() && response.ctx.input(|i| i.pointer.primary_pressed())))
}

/// The same flat well as widgets::text_field, with egui's password masking and an eye that shows what was typed.
fn vrchat_password(ui: &mut Ui, password: &mut String, width: f32, shown: &mut bool) -> egui::Response {
    let id = ui.scope_id().with("vrchat-password");
    let (rect, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
    ui.painter().rect_filled(rect, theme::radius(12.0), theme::ink_750());
    let ring = anim::toggle(ui.ctx(), id.with("ring"), ui.memory(|m| m.has_focus(id)), Spring::SNAPPY);
    if ring > 0.01 {
        ui.painter().rect_stroke(rect, theme::radius(12.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), 0.8 * ring)), egui::StrokeKind::Outside);
    }
    let eye = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(28.0, 28.0));
    let label = if *shown { tr("Hide the password") } else { tr("Show the password") };
    if vrchat_pressed(
        widgets::IconButton::new(if *shown { icons::EYE_SLASH } else { icons::KEY }, label).size(28.0, 14.0).id_salt("vrchat-eye").show_at(ui, eye),
    ) {
        *shown = !*shown;
    }
    ui.put(
        Rect::from_min_max(pos2(rect.left() + 12.0, rect.top()), pos2(eye.left() - 4.0, rect.bottom())),
        egui::TextEdit::singleline(password)
            .id(id)
            .password(!*shown)
            .frame(egui::Frame::NONE)
            .font(theme::font(13.0, weight::REGULAR))
            .text_color(theme::fg())
            .hint_text(egui::RichText::new(tr("VRChat password")).color(theme::fg_4()))
            .margin(egui::Margin::ZERO)
            .align(Align2::LEFT_CENTER),
    )
}

/// Six cells for a six-digit code (an authenticator's, an email's): digits only, each popping in as it is typed, the
/// next cell ringed in green while the field has the keys.
fn code_cells(ui: &mut Ui, code: &mut String) -> egui::Response {
    let id = ui.scope_id().with("vrchat-code-cells");
    let (cell, gap, h) = (44.0, 8.0, 50.0);
    let w = 6.0 * cell + 5.0 * gap;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    // The text edit takes the keys (and clicks) over the cells; its own text, caret and selection stay unseen.
    let resp = {
        let mut eu = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("vrchat-code-edit"));
        let v = eu.visuals_mut();
        v.text_cursor.stroke = egui::Stroke::NONE;
        v.selection.bg_fill = egui::Color32::TRANSPARENT;
        v.selection.stroke = egui::Stroke::NONE;
        eu.put(
            rect,
            egui::TextEdit::singleline(code)
                .id(id)
                .frame(egui::Frame::NONE)
                .text_color(egui::Color32::TRANSPARENT)
                .font(theme::font(13.0, weight::REGULAR))
                .char_limit(6)
                .margin(egui::Margin::ZERO)
                .desired_width(w),
        )
    };
    code.retain(|c| c.is_ascii_digit());
    let ctx = ui.ctx().clone();
    let focused = ui.memory(|m| m.has_focus(id));
    let n = code.chars().count();
    let p = ui.painter();
    for i in 0..6 {
        let r = Rect::from_min_size(pos2(rect.left() + i as f32 * (cell + gap), rect.top()), vec2(cell, h));
        let next = focused && i == n.min(5);
        let ring = anim::toggle(&ctx, id.with(("ring", i)), next, Spring::SNAPPY);
        let filled = anim::toggle(&ctx, id.with(("filled", i)), i < n, Spring::SOFT);
        p.rect_filled(r, theme::radius(12.0), theme::mix(theme::ink_750(), theme::ink_700(), filled));
        if ring > 0.01 {
            p.rect_stroke(r, theme::radius(12.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), 0.85 * ring)), egui::StrokeKind::Outside);
        }
        if let Some(c) = code.chars().nth(i) {
            let k = anim::spring_from(&ctx, id.with(("digit", i, c)), [0.55], [1.0], Spring::BOUNCY)[0];
            widgets::text(p, r.center(), Align2::CENTER_CENTER, &Txt::new(c.to_string(), 22.0 * k.clamp(0.4, 1.3)).weight(weight::SEMIBOLD));
        } else if next && anim::is_live(&ctx) {
            // A caret that blinks where the next digit goes.
            let t = anim::time(&ctx);
            if (t * 1.6).fract() < 0.6 {
                p.rect_filled(Rect::from_center_size(r.center(), vec2(2.0, 20.0)), theme::radius(1.0), theme::fg_2());
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::Text)
}

/// The signed-in account: picture with a presence ring, name, how it is kept; Sign out on the right.
fn vrchat_identity(ui: &mut Ui, name: &str, picture: Option<&egui::TextureHandle>, busy: bool, button: bool) -> bool {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 72.0), Sense::hover());
    let p = ui.painter().clone();
    let a = Rect::from_center_size(pos2(row.left() + 28.0, row.center().y), vec2(52.0, 52.0));
    p.circle_stroke(a.center(), 29.0, egui::Stroke::new(2.0, theme::alpha(theme::OK, 0.9)));
    widgets::avatar(&p, a, picture, name);
    let dot = a.center() + vec2(19.0, 19.0);
    p.circle_filled(dot, 7.0, theme::surface_strong());
    p.circle_filled(dot, 5.0, theme::OK);
    let x = a.right() + 18.0;
    widgets::text_truncated(&p, pos2(x, row.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(name, 16.0).weight(weight::SEMIBOLD), w - 220.0);
    widgets::icon(&p, pos2(x + 6.0, row.center().y + 12.0), icons::LOCK_SIMPLE, 12.0, theme::fg_3());
    widgets::text_truncated(
        &p,
        pos2(x + 18.0, row.center().y + 12.0),
        Align2::LEFT_CENTER,
        &Txt::new(tr("Connected · the session stays encrypted on this computer"), 12.0).color(theme::fg_3()),
        w - 240.0,
    );
    if !button {
        return false;
    }
    let b = Button::new(if busy { tr("Signing out…") } else { tr("Sign out") }).icon(icons::SIGN_OUT).variant(Variant::Secondary).size(Size::Sm).enabled(!busy);
    let bw = b.desired_width(ui);
    vrchat_pressed(b.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.center().y - 16.0), vec2(bw, 32.0))))
}

/// The VRChat account card while its form cannot be offered (b1203): what stands in the way, in words, never a button
/// that leads to a website under VRChat's name. Not signed in to Orbiters: the Orbiters sign-in, marked as opening the
/// browser; Orbiters said no: said so; its answer not known yet: asked, with a spinner (it is a yes by default).
fn vrchat_account_blocked(ui: &mut Ui, cx: &Cx, orbiters: bool, refused: bool) {
    use super::sign_in_words as words;
    let signing_in = cx.snap.account.state == AccountState::SigningIn;
    // What stands in the way is the row's own title: the card keeps its usual subtitle.
    section(ui, cx, 2, icons::VIRTUAL_REALITY, tr("VRChat account"), Some(tr("Your own account, kept on this computer")), |ui| {
        ui.add_space(6.0);
        if signing_in {
            super::sharing::working(ui, tr(words::FINISH_IN_BROWSER));
        } else if cx.snap.account.state == AccountState::Unknown {
            // The account not read yet at start: not "signed out", it settles in a moment.
            super::sharing::working(ui, tr(words::CHECKING));
        } else if !orbiters {
            widgets::field(ui, tr(words::ORBITERS_FIRST), Some(tr(words::ORBITERS_FIRST_WHY)), 200.0, |ui| {
                if Button::new(tr(words::SIGN_IN_ORBITERS)).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).size(Size::Sm).hint(tr(words::IN_BROWSER)).id_salt("vrchat-orbiters-first").show(ui).clicked() {
                    cx.ctl.sign_in();
                }
            });
        } else if refused {
            widgets::field(ui, tr(words::NOT_OPEN), Some(tr(words::NOT_OPEN_WHY)), 0.0, |_| {});
        } else {
            super::sharing::working(ui, tr(words::CHECKING));
        }
    });
}

fn vrchat_account(ui: &mut Ui, cx: &Cx, state: &mut VrchatForm) {
    use crate::controller::vrchat_login::{Command, Recovery};
    use orbiters_core::vrchat_api::{Secret, TwoFactor};
    let status = &cx.snap.vrchat_login;
    if status.qr.is_none() {
        ui.ctx().data_mut(|d| d.remove::<(String, usize, std::sync::Arc<Vec<bool>>)>(Id::unique("vrchat-login-qr")));
    }
    // Orbiters being checked or out of reach keeps the card (r20): the VRChat session waits, it is not signed out.
    let orbiters = matches!(cx.snap.account.state, AccountState::SignedIn { .. } | AccountState::Checking { .. } | AccountState::Offline { .. });
    // r21: a saved session being restored shows too, connecting, never as a sign-in form.
    let connecting = status.presence() == crate::controller::vrchat_login::Presence::Connecting && status.methods.is_empty();
    if !(status.allowed || status.waiting || connecting) || !orbiters {
        *state = VrchatForm::default();
        vrchat_account_blocked(ui, cx, orbiters, status.refused);
        return;
    }
    if status.busy {
        state.saw_busy = true;
    }
    if (state.saw_busy && !status.busy) || (state.pending && state.pending_revision != status.revision) {
        state.pending = false;
        state.saw_busy = false;
    }
    let busy = status.busy || state.pending;
    let subtitle = if let (Some(user), Some(through)) = (&status.user, &status.through) {
        tr!("{username}, through {device}", username = user.display_name, device = through.name)
    } else if let Some(user) = &status.user {
        tr!("Signed in as {username}", username = user.display_name)
    } else if let (true, Some(user)) = (status.waiting, &status.known) {
        tr!("{username}, waiting for Orbiters", username = user.display_name)
    } else if let (true, Some(user)) = (connecting, &status.known) {
        tr!("{username}, connecting…", username = user.display_name)
    } else if !status.methods.is_empty() {
        tr("Two-factor authentication: one more step").into()
    } else if status.qr.is_some() {
        tr("Sign in with a QR code").into()
    } else {
        tr("Your own account, kept on this computer").into()
    };
    let mut command = None;
    section(ui, cx, 2, icons::VIRTUAL_REALITY, tr("VRChat account"), Some(&subtitle), |ui| {
        ui.add_space(6.0);
        if status.waiting {
            state.picture = None;
            ui.add_space(6.0);
            super::sharing::working(ui, tr("Kept on this computer. It comes back by itself once Orbiters answers."));
        } else if connecting {
            state.picture = None;
            ui.add_space(6.0);
            // Sync 1130 S: "Getting your sign-in from <device>…" while another device gives its session.
            super::sharing::working(ui, &status.connecting_from().unwrap_or_else(|| cx.snap.account.connecting().to_string()));
        } else if let Some(user) = status.own_user() {
            if let Some(picture) = &status.picture {
                if state.picture.as_ref().is_none_or(|(id, revision, _)| id != &user.id || *revision != status.revision) {
                    let image = egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba);
                    let texture = ui.ctx().load_texture(format!("vrchat-account-{}", user.id), image, egui::TextureOptions::LINEAR);
                    state.picture = Some((user.id.clone(), status.revision, texture));
                }
            } else {
                state.picture = None;
            }
            if vrchat_identity(ui, &user.display_name, state.picture.as_ref().map(|(_, _, t)| t), busy, !status.shared) {
                command = Some(Command::SignOut);
            }
            // Sync 1130 S: a session shared with the member's other devices: here only, or everywhere, said plainly.
            if status.shared {
                widgets::separator(ui);
                widgets::field(
                    ui,
                    tr("Signed in on your other devices too"),
                    Some(tr("Your devices share this VRChat sign-in. Here only: this device forgets it, the others stay signed in. Everywhere: VRChat ends it, and every device asks you to sign in again.")),
                    300.0,
                    |ui| {
                        if Button::new(if busy { tr("Signing out…") } else { tr("Sign out everywhere") }).variant(Variant::Danger).size(Size::Sm).id_salt("vrchat-out-everywhere").enabled(!busy).confirm(ui) {
                            command = Some(Command::SignOutEverywhere { version: status.session });
                        }
                        ui.add_space(8.0);
                        if Button::new(tr("Sign out here only")).icon(icons::SIGN_OUT).variant(Variant::Secondary).size(Size::Sm).id_salt("vrchat-out-here").enabled(!busy).confirm(ui) {
                            command = Some(Command::SignOutHere { version: status.session });
                        }
                    },
                );
            }
        } else {
            state.picture = None;
            // Batch 1239: VRChat through another of the member's computers, or how it could be; signing in here stays below.
            vrchat_through(ui, status, busy, &mut command);
            ui.add_enabled_ui(!busy, |ui| {
                if status.methods.is_empty() {
                    if let Some(qr) = &status.qr {
                        vrchat_qr(ui, qr, &mut command);
                    } else {
                        // Stream V: VRCX keeps a copy here: its sign-in, taken only at this press, said in one sentence what it does.
                        let vrcx = matches!(cx.snap.launcher.source, orbiters_core::launcher::Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, .. });
                        if vrcx {
                            widgets::field(
                                ui,
                                tr("Your VRCX sign-in"),
                                Some(tr("N4N0 reads the VRChat sign-in VRCX saved on this computer and keeps its own protected copy. Signing out here leaves VRCX signed in.")),
                                300.0,
                                |ui| {
                                    if Button::new(tr("Use my VRCX sign-in")).icon(icons::SIGN_IN).size(Size::Sm).show(ui).clicked() {
                                        command = Some(Command::UseVrcx);
                                    }
                                },
                            );
                            widgets::separator(ui);
                        }
                        widgets::field(
                            ui,
                            tr("QR code"),
                            Some(tr("Scan with your phone to sign in without typing your password.")),
                            240.0,
                            |ui| {
                                if vrchat_pressed(Button::new(tr("Sign in with a QR code")).icon(icons::QR_CODE).variant(Variant::Secondary).size(Size::Sm).show(ui)) {
                                    command = Some(Command::StartQr);
                                }
                            },
                        );
                        widgets::separator(ui);
                        widgets::field(ui, tr("Username"), Some(tr("Your VRChat login name or email, not your display name.")), 300.0, |ui| {
                            widgets::text_field(ui, "vrchat-username", &mut state.username, tr("VRChat username or email"), 300.0, false);
                        });
                        widgets::separator(ui);
                        let mut enter = false;
                        widgets::field(ui, tr("Password"), Some(tr("Sent to VRChat only, never to Orbiters.")), 300.0, |ui| {
                            let response = vrchat_password(ui, &mut state.password, 300.0, &mut state.show_password);
                            enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        });
                        widgets::separator(ui);
                        ui.add_space(14.0);
                        let ready = !state.username.trim().is_empty() && !state.password.is_empty();
                        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                        let note = tr("Instead of Orbiters' shared account: friends, instances and pictures come from yours.");
                        widgets::icon(ui.painter(), pos2(row.left() + 7.0, row.center().y), icons::SHIELD_CHECK, 14.0, theme::fg_3());
                        widgets::text_truncated(
                            ui.painter(),
                            pos2(row.left() + 22.0, row.center().y),
                            Align2::LEFT_CENTER,
                            &Txt::new(note, 12.0).color(theme::fg_3()),
                            row.width() - 230.0,
                        );
                        let b = Button::new(if busy { tr("Signing in…") } else { tr("Sign in to VRChat") }).icon(icons::SIGN_IN).variant(Variant::Primary).enabled(ready);
                        let bw = b.desired_width(ui);
                        if (vrchat_pressed(b.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.top()), vec2(bw, 40.0)))) || enter) && ready {
                            command = Some(Command::SignIn { username: state.username.clone(), password: Secret(std::mem::take(&mut state.password)) });
                        }
                    }
                } else {
                    let method = state.method.get_or_insert(status.methods[0]);
                    if !status.methods.contains(method) {
                        *method = status.methods[0];
                    }
                    if status.methods.len() > 1 {
                        let before = *method;
                        let options: Vec<_> = status
                            .methods
                            .iter()
                            .map(|m| {
                                SegOption::new(
                                    *m,
                                    match m {
                                        TwoFactor::Totp => tr("Authenticator app"),
                                        TwoFactor::Email => tr("Email"),
                                        TwoFactor::Recovery => tr("Recovery code"),
                                    },
                                )
                            })
                            .collect();
                        widgets::segmented(ui, "vrchat-factor-method", method, &options, false);
                        if *method != before {
                            state.code.clear();
                        }
                        ui.add_space(6.0);
                    }
                    let hint = match method {
                        TwoFactor::Totp => tr("The six digits your authenticator app shows for VRChat now."),
                        TwoFactor::Email => tr("VRChat emailed you six digits: check your inbox and spam folder."),
                        TwoFactor::Recovery => tr("One of the recovery codes you saved when you turned two-factor authentication on."),
                    };
                    let mut enter = false;
                    let six = *method != TwoFactor::Recovery;
                    widgets::field(ui, method.label(), Some(hint), if six { 304.0 } else { 300.0 }, |ui| {
                        let response = if six {
                            code_cells(ui, &mut state.code)
                        } else {
                            widgets::text_field(ui, "vrchat-factor-code", &mut state.code, "xxxx-xxxx", 300.0, true)
                        };
                        enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    });
                    widgets::separator(ui);
                    ui.add_space(14.0);
                    let ready = if six { state.code.chars().count() == 6 } else { !state.code.trim().is_empty() };
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                    let verify =
                        Button::new(if busy { tr("Verifying…") } else { tr("Verify and sign in") }).icon(icons::SHIELD_CHECK).variant(Variant::Primary).enabled(ready);
                    let cancel = Button::new(tr("Cancel")).variant(Variant::Ghost);
                    let (vw, cw) = (verify.desired_width(ui), cancel.desired_width(ui));
                    if (vrchat_pressed(verify.show_at(ui, Rect::from_min_size(pos2(row.right() - vw, row.top()), vec2(vw, 40.0)))) || enter) && ready {
                        command = Some(Command::Verify { method: *method, code: Secret(std::mem::take(&mut state.code)) });
                    }
                    if vrchat_pressed(cancel.show_at(ui, Rect::from_min_size(pos2(row.right() - vw - 8.0 - cw, row.top()), vec2(cw, 40.0)))) {
                        command = Some(Command::Cancel);
                    }
                }
            });
        }
        if busy && !connecting {
            ui.add_space(12.0);
            super::sharing::working(ui, tr("Waiting for VRChat…"));
        }
        if let Some(error) = &status.error {
            ui.add_space(12.0);
            orbiters_ui::feedback::banner(ui, Id::unique(("vrchat-login-error", error)), widgets::Tone::Danger, error, false);
            let retry = match status.recovery {
                Recovery::Resume => Some((tr("Retry the saved session"), icons::ARROW_CLOCKWISE, Command::Resume)),
                Recovery::RemoveSavedSession => Some((tr("Remove the saved session"), icons::TRASH, Command::SignOut)),
                Recovery::None => None,
            };
            if let Some((label, glyph, retry)) = retry {
                ui.add_space(10.0);
                let b = Button::new(label).icon(glyph).variant(Variant::Secondary).size(Size::Sm).enabled(!busy);
                let bw = b.desired_width(ui);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                if vrchat_pressed(b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 32.0)))) {
                    command = Some(retry);
                }
            }
        }
        ui.add_space(4.0);
    });
    if let Some(command) = command {
        state.pending = true;
        state.pending_revision = status.revision;
        state.saw_busy = false;
        state.code.clear();
        cx.ctl.vrchat_login(command);
        orbiters_ui::anim::wake(ui.ctx());
    }
}

/// The computer VRChat is used through while nobody is signed in here, or could be.
fn vrchat_through(ui: &mut Ui, status: &crate::controller::vrchat_login::Status, busy: bool, command: &mut Option<crate::controller::vrchat_login::Command>) {
    use crate::controller::vrchat_login::{Command, ThroughOffer};
    let no_way = |device: &str| tr!("This computer has no direct way to {device}. N4N0 has to run on both, and both have to reach each other directly, for example on the same network. Until then, you can sign in on this computer with the form below.", device = device);
    if let Some(through) = &status.through {
        let hint = if through.live && through.acts() {
            tr("This computer uses VRChat through that one, and your sign-in stays there. To sign in on this computer, use the form below.").to_string()
        } else if through.live && through.acts == crate::controller::vrchat_login::Acts::Unknown {
            tr("Checking the other computer…").to_string()
        } else if through.live {
            tr("This computer shows your VRChat through that one. To send or change something, use that one. To sign in on this computer, use the form below.").to_string()
        } else if matches!(status.through_offer, Some(ThroughOffer::NoWay(_))) {
            no_way(&through.name)
        } else {
            tr!("{device} can't be reached right now.", device = through.name)
        };
        widgets::field(ui, &tr!("Through {device}", device = through.name), Some(&hint), 0.0, |_| {});
        widgets::separator(ui);
        return;
    }
    match &status.through_offer {
        Some(ThroughOffer::Use(device)) => {
            widgets::field(ui, tr("Signed in on another of your computers"), Some(tr("This computer can use VRChat through that one. Your sign-in stays there.")), 300.0, |ui| {
                if vrchat_pressed(Button::new(&tr!("Use VRChat through {device}", device = device)).icon(icons::DESKTOP).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).show(ui)) {
                    *command = Some(Command::UseThrough);
                }
            });
            widgets::separator(ui);
        }
        Some(ThroughOffer::Update(device)) => {
            widgets::field(ui, tr("Signed in on another of your computers"), Some(&tr!("Update N4N0 on {device} to use VRChat through it.", device = device)), 0.0, |_| {});
            widgets::separator(ui);
        }
        Some(ThroughOffer::NoWay(device)) => {
            widgets::field(ui, tr("Signed in on another of your computers"), Some(&no_way(device)), 0.0, |_| {});
            widgets::separator(ui);
        }
        None => {}
    }
}

/// VRChat QR code (device authorization) sign-in steps inside the VRChat account card.
fn vrchat_qr(ui: &mut Ui, qr: &crate::controller::vrchat_login::QrLogin, command: &mut Option<crate::controller::vrchat_login::Command>) {
    use crate::controller::vrchat_login::{Command, QrState};
    match &qr.state {
        QrState::Starting => {
            ui.add_space(6.0);
            super::sharing::working(ui, tr("Getting a QR code from VRChat…"));
            ui.add_space(14.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
            let cancel = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm);
            let cw = cancel.desired_width(ui);
            if vrchat_pressed(cancel.show_at(ui, Rect::from_min_size(pos2(row.right() - cw, row.top()), vec2(cw, 32.0)))) {
                *command = Some(Command::Cancel);
            }
        }
        QrState::Waiting { url } => {
            let w = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(w, 204.0), Sense::hover());
            let p = ui.painter().clone();
            widgets::frame(&p, rect, 16.0, theme::surface_soft());
            let side = rect.height() - 32.0;
            let card = Rect::from_min_size(pos2(rect.left() + 16.0, rect.top() + 16.0), vec2(side, side));
            // (Black on white whatever the theme: a camera reads it.)
            orbiters_ui::retro::keep(&p, card);
            p.rect_filled(card, theme::radius(12.0), egui::Color32::WHITE);
            let id = Id::unique("vrchat-login-qr");
            let kept: Option<(String, usize, std::sync::Arc<Vec<bool>>)> = ui.ctx().data(|d| d.get_temp(id));
            let (n, dark) = match kept {
                Some((cached_url, n, dark)) if cached_url == *url => (n, dark),
                _ => {
                    let (n, dark) = match qrcode::QrCode::new(url.as_bytes()) {
                        Ok(code) => (code.width(), code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect()),
                        Err(_) => (0, Vec::new()),
                    };
                    let dark = std::sync::Arc::new(dark);
                    ui.ctx().data_mut(|d| d.insert_temp(id, (url.clone(), n, dark.clone())));
                    (n, dark)
                }
            };
            if n > 0 {
                let inner = card.shrink(12.0);
                let module = inner.width() / n as f32;
                for (i, _) in dark.iter().enumerate().filter(|(_, d)| **d) {
                    let (gx, gy) = ((i % n) as f32, (i / n) as f32);
                    p.rect_filled(
                        Rect::from_min_size(pos2(inner.left() + gx * module, inner.top() + gy * module), vec2(module + 0.35, module + 0.35)),
                        0.0,
                        egui::Color32::BLACK,
                    );
                }
            }
            let x = card.right() + 20.0;
            let room = (rect.right() - 16.0 - x).max(120.0);
            widgets::text_truncated(&p, pos2(x, rect.top() + 34.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Scan to sign in")), 17.0).weight(weight::SEMIBOLD), room);
            let job = Txt::new(tr("Scan with a phone signed in to VRChat, then approve the sign-in."), 13.0).color(theme::fg_2()).line_height(19.0).job(room);
            let g = p.layout_job(job);
            p.galley(pos2(x, rect.top() + 54.0), g, theme::fg_2());

            let status_y = rect.bottom() - 68.0;
            let waiting_text = match qr.expires_at {
                Some(exp) => {
                    let rem = if exp > 1_000_000_000 {
                        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                        let rem = (exp - since.as_secs() as i64).max(0);
                        // The countdown's own need: one frame when the shown second changes (the spinner beside it
                        // rests once the window is left alone, and "expires in" must not stop with it).
                        if rem > 0 && anim::is_live(ui.ctx()) {
                            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1).saturating_sub(std::time::Duration::from_nanos(u64::from(since.subsec_nanos()))));
                        }
                        rem
                    } else {
                        exp.max(0)
                    };
                    let time = format!("{}:{:02}", rem / 60, rem % 60);
                    tr!("Waiting for approval · expires in {time}", time = time)
                }
                None => tr("Waiting for approval…").to_string(),
            };
            orbiters_ui::feedback::spinner(&p, pos2(x + 7.0, status_y), 6.5, 2.0, theme::accent());
            widgets::text_truncated(&p, pos2(x + 22.0, status_y), Align2::LEFT_CENTER, &Txt::new(waiting_text, 12.5).color(theme::fg_3()), room - 22.0);

            let back = Button::new(tr("Use password instead")).variant(Variant::Ghost).size(Size::Sm);
            let bw = back.desired_width(ui).min(room);
            if vrchat_pressed(back.show_at(ui, Rect::from_min_size(pos2(x, rect.bottom() - 44.0), vec2(bw, 32.0)))) {
                *command = Some(Command::Cancel);
            }
        }
        QrState::Expired => {
            ui.add_space(6.0);
            orbiters_ui::feedback::banner(ui, Id::unique("vrchat-qr-expired"), widgets::Tone::Warn, tr("That QR code expired before it was approved."), false);
            ui.add_space(12.0);
            vrchat_qr_retry_row(ui, tr("Get a new QR code"), command);
        }
        QrState::Denied => {
            ui.add_space(6.0);
            orbiters_ui::feedback::banner(ui, Id::unique("vrchat-qr-denied"), widgets::Tone::Danger, tr("The QR code sign-in was declined."), false);
            ui.add_space(12.0);
            vrchat_qr_retry_row(ui, tr("Try again"), command);
        }
        QrState::Failed(msg) => {
            ui.add_space(6.0);
            orbiters_ui::feedback::banner(ui, Id::unique(("vrchat-qr-failed", msg)), widgets::Tone::Danger, msg, false);
            ui.add_space(12.0);
            vrchat_qr_retry_row(ui, tr("Try again"), command);
        }
    }
}

fn vrchat_qr_retry_row(ui: &mut Ui, retry_label: &str, command: &mut Option<crate::controller::vrchat_login::Command>) {
    use crate::controller::vrchat_login::Command;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let retry = Button::new(retry_label).icon(icons::ARROW_CLOCKWISE).variant(Variant::Primary);
    let back = Button::new(tr("Use password instead")).variant(Variant::Ghost);
    let (rw, bw) = (retry.desired_width(ui), back.desired_width(ui));
    if vrchat_pressed(retry.show_at(ui, Rect::from_min_size(pos2(row.right() - rw, row.top()), vec2(rw, 40.0)))) {
        *command = Some(Command::StartQr);
    }
    if vrchat_pressed(back.show_at(ui, Rect::from_min_size(pos2(row.right() - rw - 8.0 - bw, row.top()), vec2(bw, 40.0)))) {
        *command = Some(Command::Cancel);
    }
}
/// Folder row: label, path, Change button. True when Change was clicked.
fn folder_field(ui: &mut Ui, label: &str, description: Option<&str>, value: &std::path::Path) -> bool {
    let shown = value.display().to_string();
    let mut clicked = false;
    let desc = description.unwrap_or(&shown);
    widgets::field(ui, label, Some(desc), if description.is_some() { 380.0 } else { 110.0 }, |ui| {
        clicked = Button::new(tr("Change")).icon(icons::FOLDER).size(Size::Sm).show(ui).clicked();
        if description.is_some() {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(260.0, 20.0), Sense::hover());
            widgets::text_truncated(ui.painter(), r.right_center(), Align2::RIGHT_CENTER, &Txt::new(&shown, 12.0).color(theme::fg_3()), 260.0);
        }
    });
    clicked
}

/// The system's default microphone, as a choice among microphones (each system names its own).
pub(crate) fn default_mic() -> &'static str {
    tr(crate::words::DEFAULT_MIC)
}

/// A chip to choose a source (a Spout sender, a microphone, a sound device); `key` names the choice it makes, for the
/// registry of Settings ([`widgets::mark_control`]).
pub(super) fn source_chip(ui: &mut Ui, key: &str, label: &str, active: bool) -> egui::Response {
    let t = Txt::new(label, 12.0).color(if active { theme::fg() } else { theme::fg_2() });
    let s = widgets::text_size(ui, &t);
    let (r, resp) = ui.allocate_exact_size(vec2(s.x + 24.0, 30.0), Sense::click());
    widgets::mark_control(key, "chip", r);
    let hover = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let press = anim::toggle(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let rr = Rect::from_center_size(r.center(), r.size() * (1.0 - 0.05 * press));
    let bg = if active { theme::ink_600() } else { theme::mix(theme::control(), theme::ink_600(), 0.5 * hover) };
    ui.painter().rect_filled(rr, theme::radius(15.0), orbiters_ui::retro::chosen(bg, f32::from(active)));
    widgets::text(ui.painter(), rr.center(), Align2::CENTER_CENTER, &t);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// How Orbiters appears around VRChat's menus: a switch for each of them, how the tiles follow the hand, and what stands
/// in the way now. (Where N4N0's own menu shows is with N4N0's menu, in [`super::settings_n4n0::menu_card`].)
fn orbit_settings(ui: &mut egui::Ui, snap: &Snapshot, orbit: &mut orbiters_core::settings::OrbitSettings, closing: (&mut super::closing_row::State, bool), reset: &mut bool, allow: &mut Option<crate::state::OrbitNeeds>) -> bool {
    let mut apply = false;
    let here = orbiters_core::here::HERE;
    widgets::field(ui, tr("Around the Action Menu's wheel"), Some(tr(registry::AROUND_WHEEL)), 48.0, |ui| {
        apply |= widgets::toggle(ui, "orbit-wheel", &mut orbit.wheel);
    });
    if here.vr_overlay && orbit.wheel {
        widgets::separator(ui);
        widgets::field(ui, tr("Left hand ring"), Some(tr(registry::WHEEL_LEFT)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "orbit-wheel-left", &mut orbit.wheel_left);
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Right hand ring"), Some(tr(registry::WHEEL_RIGHT)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "orbit-wheel-right", &mut orbit.wheel_right);
        });
    }
    if orbiters_core::here::camera_frames() {
        orbit_camera(ui, snap, orbit, &mut apply);
    }
    if here.vr_overlay {
        widgets::separator(ui);
        widgets::field(ui, tr("A 3D capture stays in VRChat's world"), Some(tr("In a headset: walking, turning, jumping or being moved in VRChat moves you through a capture shown around you, or left small in the room, as through the world itself. Off, it stays in your room.")), 48.0, |ui| {
            apply |= widgets::toggle(ui, "orbit-immersive-turn", &mut orbit.immersive_turn);
        });
    }
    widgets::separator(ui);
    widgets::field(ui, tr("Around the Quick Menu"), Some(tr(registry::AROUND_QUICK_MENU)), 48.0, |ui| {
        apply |= widgets::toggle(ui, "orbit-quick-menu", &mut orbit.quick_menu);
    });
    // The page's size (batch 1202 round 3, Enzo: "Make the all tools menu scalable with a setting in the settings page"), around VRChat's window.
    widgets::separator(ui);
    let pages = [SegOption::new(0.8f32, "80 %"), SegOption::new(0.9f32, "90 %"), SegOption::new(1.0f32, "100 %")]; // i18n: not shown (numbers)
    widgets::field(ui, tr(registry::PAGE_SIZE_DESKTOP), Some(tr(registry::PAGE_SIZE_DESKTOP_WHY)), 300.0, |ui| {
        apply |= widgets::segmented(ui, "orbit-page-size-desktop", &mut orbit.page_size_desktop, &pages, true);
    });
    // Optimized, Normal, or Best look, as on the overlay's own Settings page.
    widgets::separator(ui);
    {
        use orbiters_core::settings::MenuRendering;
        let ways = [
            SegOption::new(MenuRendering::Optimized, tr("Optimized")),
            SegOption::new(MenuRendering::Normal, orbiters_i18n::tr_ctx("rendering", "Normal")),
            SegOption::new(MenuRendering::BestLook, tr("Best look")),
        ];
        widgets::field(ui, tr(registry::RENDERING), Some(tr(registry::RENDERING_WHY)), 340.0, |ui| {
            apply |= widgets::segmented(ui, "orbit-rendering", &mut orbit.rendering, &ways, true);
        });
    }
    if cfg!(target_os = "macos") {
        use orbiters_core::settings::{OrbitSettings, WheelPick};
        widgets::separator(ui);
        let picks = [SegOption::new(WheelPick::Both, tr("Scroll or rest")), SegOption::new(WheelPick::Scroll, tr("Scroll")), SegOption::new(WheelPick::Rest, tr("Rest"))];
        widgets::field(ui, tr("Open a tool around the wheel"), Some(tr(registry::WHEEL_PICK)), 300.0, |ui| {
            apply |= widgets::segmented(ui, "orbit-wheel-pick", &mut orbit.wheel_pick, &picks, true);
        });
        widgets::separator(ui);
        let (least, most) = (*OrbitSettings::WHEEL_REST_MS.start() as f32, *OrbitSettings::WHEEL_REST_MS.end() as f32);
        let mut rest = orbit.wheel_rest_ms as f32;
        widgets::field(ui, tr("How long a rest opens it"), Some(tr(registry::WHEEL_REST)), 300.0, |ui| {
            if widgets::slider(ui, "orbit-wheel-rest", &mut rest, least..=most, 50.0, |v| format!("{:.2} s", v / 1000.0)) {
                orbit.wheel_rest_ms = rest.round() as u32;
                apply = true;
            }
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Use VRChat's mouse and camera"), Some(tr(registry::MOUSE_AND_CAMERA)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "orbit-mouse-and-camera", &mut orbit.mac_mouse_and_camera);
        });
        widgets::separator(ui);
        widgets::field(ui, tr("Keep a picture when a menu is not found"), Some(tr(registry::KEEP_LOOKS)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "orbit-keep-looks", &mut orbit.keep_looks);
        });
    }
    if here.vr_overlay {
        orbit_headset(ui, orbit, closing, reset, &mut apply);
    }
    let (now, needs) = orbit_now(snap);
    if let Some(now) = now {
        widgets::separator(ui);
        widgets::field(ui, tr("Right now"), Some(&now), if needs.is_some() { 220.0 } else { 48.0 }, |ui| {
            let Some(needs) = needs else { return };
            let words = match needs {
                crate::state::OrbitNeeds::ScreenRecording => tr("Allow screen recording"),
                crate::state::OrbitNeeds::InputMonitoring => tr("Allow Input Monitoring"),
            };
            if Button::new(words).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                *allow = Some(needs);
            }
        });
    }
    apply
}

/// What stands in the way of the panels around VRChat's menus now, in words, and what macOS must be asked for, if anything.
pub(super) fn orbit_now(snap: &Snapshot) -> (Option<String>, Option<crate::state::OrbitNeeds>) {
    #[cfg(target_os = "macos")]
    {
        // The panels' own word while a game runs; with none, whether macOS would let them see one is asked here, at most every two seconds.
        static ASKED: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
        if snap.launcher.desktop_game.is_some() {
            let now = snap.orbit.note.as_deref().or(snap.orbit.pointing.map(crate::state::OrbitPointing::words));
            return (now.map(|now| tr(now).to_string()), snap.orbit.needs);
        }
        let mut asked = ASKED.locked();
        let allowed = match *asked {
            Some((at, allowed)) if at.elapsed().as_secs() < 2 => allowed,
            _ => {
                let allowed = orbiters_core::mac_windows::screen_recording() != Some(false);
                *asked = Some((std::time::Instant::now(), allowed));
                allowed
            }
        };
        if allowed {
            (Some(tr("They appear once VRChat runs.").to_string()), None)
        } else {
            (Some(tr(crate::state::OrbitNeeds::ScreenRecording.words()).to_string()), Some(crate::state::OrbitNeeds::ScreenRecording))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let now = if !orbiters_core::osc::VRCHAT_RUNS_HERE {
            Some(tr("VRChat runs on another computer here, so nothing can appear around its menus.").to_string())
        } else if let Some(note) = &snap.orbit.note {
            Some(tr(note).to_string())
        } else if snap.vrchat.running {
            None
        } else {
            Some(tr("They appear once VRChat runs.").to_string())
        };
        (now, None)
    }
}

/// The tiles around VRChat's camera.
fn orbit_camera(ui: &mut egui::Ui, snap: &Snapshot, orbit: &mut orbiters_core::settings::OrbitSettings, apply: &mut bool) {
    widgets::separator(ui);
    widgets::field(ui, tr("Around the camera"), Some(tr("3D pictures, Manual 3D pic and the QR code beside VRChat's camera. In a headset they appear where VRChat opens it and move with the hand that holds it; in desktop mode, at the left of its panel.")), 48.0, |ui| {
        *apply |= widgets::toggle(ui, "orbit-camera", &mut orbit.camera_tiles);
    });
    // Silent: on by default since batch 1213, it shows nothing and asks nothing (finding the camera on screen and lining up are in Advanced
    // calibration, batch 1227 D round 3: power users only).
    if orbit.camera_tiles && orbiters_core::here::HERE.vr_overlay {
        widgets::separator(ui);
        widgets::field(ui, tr("Reposition on grab"), Some(tr("With N4N0 on your avatar, the tools follow VRChat's camera once it is seen moving with your hand and line up on its marks while you hold it and for a few seconds after you put it down. A grip that doesn't pick it up never moves them.")), 48.0, |ui| {
            *apply |= widgets::toggle(ui, "orbit-camera-grab-reposition", &mut orbit.camera_grab_reposition);
        });
    }
    if orbiters_core::here::HERE.eye_picture {
        widgets::separator(ui);
        widgets::field(ui, tr("QR codes in view"), Some(tr("In a headset, the QR codes you look at are marked where they are, with the site each one opens. Point at one and pull the trigger to open its page; nothing opens by itself.")), 48.0, |ui| {
            *apply |= widgets::toggle(ui, "orbit-codes-in-view", &mut orbit.codes_in_view);
        });
    }
    if let Some(why) = snap.orbit.camera_note.as_ref().filter(|_| orbit.camera_tiles) {
        widgets::separator(ui);
        widgets::field(ui, tr("The camera's tiles, right now"), Some(tr(why)), 48.0, |_| {});
    }
}

/// What lines the camera's tools up with VRChat's camera for the avatar worn (batch 1129 J round 2): the person's own lining up, Orbiters' measure, or
/// nothing yet; and the two things the tools beside the camera do too, from here: line up in VR (asked of the overlay through the fits' file, it
/// begins where the camera's tools show next) and Reset (forgets the person's lining up of that avatar).
fn camera_line_up(ui: &mut egui::Ui, snap: &Snapshot) {
    use crate::camera_fits::FitFrom;
    let avatar = snap.n4n0.avatar_id.clone();
    let name = snap.n4n0.states.avatar_name.clone().filter(|_| snap.n4n0.states.avatar_id == avatar).or_else(|| avatar.clone());
    let fits = camera_fits();
    let from = fits.for_avatar(avatar.as_deref()).map(|(_, from)| from).filter(|from| *from != FitFrom::Latest);
    let disagreed = avatar.as_deref().and_then(|id| fits.disagreements.get(id)).copied();
    let said = camera_line_up_words(name.as_deref(), from, disagreed, fits.line_up_asked);
    widgets::field(ui, tr(registry::CAMERA_LINE_UP), Some(&said), 300.0, |ui| {
        ui.horizontal(|ui| {
            let asked = fits.line_up_asked;
            let line_up = Button::new(tr("Line up in VR"))
                .icon(icons::FRAME_CORNERS)
                .variant(Variant::Secondary)
                .size(Size::Sm)
                .enabled(!asked)
                .id_salt("orbit-camera-line-up")
                .hint(if asked { tr("Asked already: it begins where the camera's tools show next in VR") } else { tr("Drag the tools onto VRChat's camera in VR, from where they show next") });
            if line_up.show(ui).clicked() {
                change_camera_fits(|fits| fits.line_up_asked = true);
            }
            let mine = from == Some(FitFrom::Person);
            let reset = Button::new(tr("Reset lining up"))
                .icon(icons::ARROW_COUNTER_CLOCKWISE)
                .variant(Variant::Secondary)
                .size(Size::Sm)
                .enabled(mine)
                .id_salt("orbit-camera-line-up-reset")
                .hint(if mine { tr("Forgets your lining up for this avatar: the tools go back to where Orbiters measured VRChat's camera.") } else { tr("Nothing to reset: you have not lined up this avatar") });
            if reset.show(ui).clicked() {
                let avatar = avatar.clone();
                change_camera_fits(move |fits| {
                    fits.forget_person(avatar.as_deref());
                });
            }
        });
    });
}

/// What the camera's lining up row says: for which avatar, who lined it up, whether Orbiters' own measure disagrees with the person's (only said:
/// theirs is kept until they reset it), and whether a lining up waits for the headset.
pub(super) fn camera_line_up_words(name: Option<&str>, from: Option<crate::camera_fits::FitFrom>, disagreed: Option<crate::camera_fits::Disagreement>, asked: bool) -> String {
    use crate::camera_fits::{FitFrom, DISAGREEMENTS_SAID};
    let mut said = match (name, from) {
        (None, _) => tr("VRChat has not said which avatar you wear yet. Lining up is kept for the avatar worn.").to_string(),
        (Some(name), Some(FitFrom::Person)) => tr!("Lined up by you for {avatar}. Orbiters keeps it until you reset it.", avatar = name),
        (Some(name), Some(_)) => tr!("Measured by Orbiters for {avatar}.", avatar = name),
        (Some(name), None) => tr!("Not measured yet for {avatar}: the tools open where VRChat usually puts its camera, and settle when Orbiters sees it.", avatar = name),
    };
    if let Some(d) = disagreed.filter(|d| d.openings >= DISAGREEMENTS_SAID && from == Some(FitFrom::Person)) {
        said.push(' ');
        said.push_str(&tr!("At {count} openings Orbiters saw VRChat's camera about {mm} mm from your lining up. Reset if the tools sit off it.", count = d.openings, mm = d.last_mm.round() as i32));
    }
    if asked {
        said.push(' ');
        said.push_str(tr("Lining up begins the next time the camera's tools show in VR."));
    }
    said
}

/// What Settings last read of the camera's fits, and when.
static CAMERA_FITS: std::sync::Mutex<Option<(std::time::Instant, crate::camera_fits::Fits)>> = std::sync::Mutex::new(None);

/// The camera's fits as the overlay keeps them, read again at most once a second while Settings shows them (the overlay writes the file).
fn camera_fits() -> crate::camera_fits::Fits {
    use crate::camera_fits::Fits;
    use orbiters_core::locks::Locked as _;
    let mut kept = CAMERA_FITS.locked();
    match kept.as_ref() {
        Some((at, fits)) if at.elapsed() < std::time::Duration::from_secs(1) => fits.clone(),
        _ => {
            let fits = Fits::load();
            *kept = Some((std::time::Instant::now(), fits.clone()));
            fits
        }
    }
}

/// What Settings kept of the fits is forgotten: read again at the next frame (tests write the file under it).
#[cfg(test)]
pub(super) fn forget_camera_fits() {
    use orbiters_core::locks::Locked as _;
    *CAMERA_FITS.locked() = None;
}

/// Changes the fits' file (read fresh, written whole), and what Settings shows of it at once.
fn change_camera_fits(change: impl FnOnce(&mut crate::camera_fits::Fits)) {
    let mut fits = crate::camera_fits::Fits::load();
    change(&mut fits);
    fits.save();
    use orbiters_core::locks::Locked as _;
    *CAMERA_FITS.locked() = Some((std::time::Instant::now(), fits));
}

/// What is the headset's alone.
fn orbit_headset(ui: &mut egui::Ui, orbit: &mut orbiters_core::settings::OrbitSettings, closing: (&mut super::closing_row::State, bool), reset: &mut bool, apply: &mut bool) {
    widgets::separator(ui);
    let sizes = [SegOption::new(0.8f32, tr("Smaller")), SegOption::new(1.0f32, tr("As measured")), SegOption::new(1.25f32, tr("Larger"))];
    widgets::field(ui, tr("Panels' size in VR"), Some(tr("If they sit too near or too far from VRChat's menu in your headset.")), 300.0, |ui| {
        *apply |= widgets::segmented(ui, "orbit-vr-size", &mut orbit.vr_size, &sizes, true);
    });
    widgets::separator(ui);
    // Every step the headset's own stepper has, from 60 % (batch 1205: it stopped at 100 %).
    let words: Vec<String> = orbiters_core::settings::OrbitSettings::PAGE_SIZES_VR.iter().map(|s| format!("{:.0} %", s * 100.0)).collect(); // i18n: not shown (numbers)
    let pages: Vec<SegOption<f32>> = orbiters_core::settings::OrbitSettings::PAGE_SIZES_VR.iter().zip(&words).map(|(s, w)| SegOption::new(*s, w.as_str())).collect();
    let wide = widgets::segmented_width(ui, &pages, true).clamp(300.0, 420.0);
    widgets::field(ui, tr(registry::PAGE_SIZE_VR), Some(tr(registry::PAGE_SIZE_VR_WHY)), wide, |ui| {
        *apply |= widgets::segmented(ui, "orbit-page-size-vr", &mut orbit.page_size_vr, &pages, true);
    });
    widgets::separator(ui);
    use orbiters_core::settings::VrMotion;
    let motions = [SegOption::new(VrMotion::Springy, tr("Springy")), SegOption::new(VrMotion::Matched, tr("Match VRChat"))];
    let said = match orbit.vr_motion {
        VrMotion::Springy => tr("The tiles around VRChat's menus each follow your hand on a little spring of their own."),
        VrMotion::Matched => tr("The tiles around VRChat's menus stay rigid, and trail your hand as VRChat's menu does."),
    };
    widgets::field(ui, tr("How they follow your hand in VR"), Some(said), 300.0, |ui| {
        *apply |= widgets::segmented(ui, "orbit-vr-motion", &mut orbit.vr_motion, &motions, true);
    });
    widgets::separator(ui);
    widgets::field(ui, tr(registry::PAGES_ON_HAND), Some(tr(registry::PAGES_ON_HAND_WHY)), 48.0, |ui| {
        *apply |= widgets::toggle(ui, "orbit-vr-pages-on-controller", &mut orbit.vr_pages_on_controller);
    });
    widgets::separator(ui);
    if crate::closing_look::DRAWN_HERE {
        *apply |= super::closing_row::row(ui, closing.0, orbit, closing.1);
        widgets::separator(ui);
    }
    let smoothing = |v: f32| if v == 0.0 { tr_ctx("smoothing", "None").to_string() } else { format!("{v:.0} ms") };
    widgets::field(ui, tr("Smoothing on the Quick Menu"), Some(tr("How softly what is rigid follows your hand: what opens in front of VRChat's menu, always, and the tiles when they match it. About 35 ms lines up with VRChat.")), 300.0, |ui| {
        *apply |= widgets::slider(ui, "orbit-vr-smoothing-quick-menu", &mut orbit.vr_smoothing_quick_menu_ms, 0.0..=150.0, 1.0, smoothing);
    });
    widgets::field(ui, tr("Smoothing on the wheel"), Some(tr("The same around VRChat's Action Menu. About 20 ms lines up with VRChat.")), 300.0, |ui| {
        *apply |= widgets::slider(ui, "orbit-vr-smoothing-wheel", &mut orbit.vr_smoothing_wheel_ms, 0.0..=150.0, 1.0, smoothing);
    });
    // Both back to what was measured to match VRChat's own menus (the defaults), at once, as the sliders write them.
    let (quick, wheel) = orbiters_core::settings::OrbitSettings::measured_smoothing();
    let back = tr!("Back to {quick} on the Quick Menu and {wheel} on the wheel: the values measured to match VRChat's own menus.", quick = smoothing(quick), wheel = smoothing(wheel));
    widgets::field(ui, tr("Reset the smoothing"), Some(&back), 300.0, |ui| {
        let done = orbit.smoothing_as_measured();
        let b = Button::new(tr("Reset"))
            .icon(icons::ARROW_COUNTER_CLOCKWISE)
            .variant(Variant::Secondary)
            .size(Size::Sm)
            .enabled(!done)
            .id_salt("orbit-vr-smoothing-reset")
            .hint(if done { tr("Both are already the values measured to match VRChat") } else { tr("Puts both smoothings back to the values measured to match VRChat") });
        if b.show(ui).clicked() {
            orbit.vr_smoothing_quick_menu_ms = quick;
            orbit.vr_smoothing_wheel_ms = wheel;
            *apply = true;
            *reset = true;
        }
    });
    // Where a press of VRChat's menu button stops being the Quick Menu's and becomes the wheel's: VRChat publishes no figure.
    widgets::separator(ui);
    use orbiters_core::settings::OrbitSettings;
    let (least, most) = (*OrbitSettings::VR_WHEEL_HOLD_MS.start() as f32, *OrbitSettings::VR_WHEEL_HOLD_MS.end() as f32);
    let mut hold = orbit.vr_wheel_hold_ms.clamp(least as u32, most as u32) as f32;
    let about = tr!("{about} By default {seconds}.", about = tr(registry::WHEEL_HOLD), seconds = format!("{:.2} s", OrbitSettings::DEFAULT_WHEEL_HOLD_MS as f32 / 1000.0));
    widgets::field(ui, tr("Hold time for the wheel menu"), Some(&about), 300.0, |ui| {
        if widgets::slider(ui, "orbit-vr-wheel-hold", &mut hold, least..=most, 10.0, |v| format!("{:.2} s", v / 1000.0)) {
            orbit.vr_wheel_hold_ms = hold.round() as u32;
            *apply = true;
        }
    });
}

/// How many notices Settings shows (the file keeps more).
const LOG_SHOWN: usize = 400;

/// Every notice the app showed (`orbiters_core::notice_log`), newest first: a toast is gone in seconds, and an error
/// nobody had the time to read is still here. They are rows of the page itself (it is the one place that scrolls), the
/// first ones at once and the others a press of Show more away.
fn notice_log(ui: &mut Ui, shown: &mut usize) {
    let logs = orbiters_core::paths::logs_dir();
    let file = orbiters_core::notice_log::file(&logs);
    // Read again only when the file changed, and stat at most once every 2 s while visible (never hit the filesystem
    // on every mouse-move/scroll frame, and never spin repaints while unfocused or scrolled out of view).
    let id = Id::unique("settings-notice-log");
    let now_inst = std::time::Instant::now();
    let kept: Option<(std::time::Instant, Option<std::time::SystemTime>, std::sync::Arc<Vec<orbiters_core::notice_log::Entry>>)> = ui.ctx().data(|d| d.get_temp(id));
    let entries = match kept {
        Some((checked, _, entries)) if now_inst.saturating_duration_since(checked) < std::time::Duration::from_secs(2) => entries,
        Some((_, at, entries)) => {
            let changed = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            let entries = if at == changed { entries } else { std::sync::Arc::new(orbiters_core::notice_log::newest(&logs, LOG_SHOWN)) };
            ui.ctx().data_mut(|d| d.insert_temp(id, (now_inst, changed, entries.clone())));
            entries
        }
        None => {
            let changed = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            let entries = std::sync::Arc::new(orbiters_core::notice_log::newest(&logs, LOG_SHOWN));
            ui.ctx().data_mut(|d| d.insert_temp(id, (now_inst, changed, entries.clone())));
            entries
        }
    };
    if anim::is_live(ui.ctx()) && !anim::is_resting(ui.ctx()) && ui.is_visible() {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
    }
    ui.add_space(8.0);
    app_log(ui, &logs);
    widgets::separator(ui);
    if entries.is_empty() {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        widgets::text(ui.painter(), pos2(row.left(), row.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Nothing yet."), 13.0).color(theme::fg_3()));
        return;
    }
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let mut bu = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(egui::Align::Center)));
    bu.spacing_mut().item_spacing = vec2(8.0, 0.0);
    if Button::new(tr("Show the file")).icon(icons::FOLDER_OPEN).variant(Variant::Ghost).size(Size::Sm).id_salt("notice-log-file").show(&mut bu).clicked() {
        super::editor::files::reveal(&file).or_log("a folder could not be shown");
    }
    if Button::new(tr("Copy all")).icon(icons::COPY).variant(Variant::Ghost).size(Size::Sm).id_salt("notice-log-copy").show(&mut bu).clicked() {
        let text: Vec<String> = entries.iter().map(|e| format!("{}  {}  {}", super::local_time_unix(e.at.max(0) as u64), e.kind, e.text)).collect();
        ui.ctx().copy_text(text.join("\n"));
    }
    *shown = (*shown).max(LOG_FIRST);
    {
        for entry in entries.iter().take(*shown) {
            let colour = match entry.kind.as_str() {
                "error" => theme::DANGER,
                "warning" => theme::WARN,
                "success" => theme::OK,
                "detail" => theme::fg_4(),
                _ => theme::fg_3(),
            };
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            if !ui.is_rect_visible(row) {
                continue;
            }
            let p = ui.painter();
            p.circle_filled(pos2(row.left() + 5.0, row.center().y), 3.5, colour);
            let time = widgets::text(p, pos2(row.left() + 18.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(super::local_time_unix(entry.at.max(0) as u64), 12.0).color(theme::fg_3()).mono());
            let one_line = entry.text.replace('\n', " ");
            let text_colour = if entry.kind == "detail" { theme::fg_3() } else { theme::fg_2() };
            widgets::text_truncated(p, pos2(time.right() + 12.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(&one_line, 12.5).color(text_colour), row.right() - time.right() - 20.0);
            ui.interact(row, id.with(("row", entry.at, one_line.len())), Sense::hover()).on_hover_text(&entry.text);
        }
    }
    if entries.len() > *shown {
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let mut bu = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(egui::Align::Center)));
        let more = tr!("Show more ({count} more)", count = entries.len() - *shown);
        if Button::new(&more).variant(Variant::Ghost).size(Size::Sm).id_salt("notice-log-more").show(&mut bu).clicked() {
            *shown += 100;
        }
        ui.add_space(8.0);
    }
}

/// How many errors of the app's own log are copied.
const APP_LOG_COPIED: usize = 60;

/// The app's own log (`orbiters_core::app_log`), for who helps to find out what went wrong: a row of the card like any
/// other, its folder and its last errors at its right.
fn app_log(ui: &mut Ui, logs: &std::path::Path) {
    let folder = Button::new(tr("Open the log folder")).icon(icons::FOLDER_OPEN).variant(Variant::Ghost).size(Size::Sm).id_salt("app-log-folder");
    let copy = Button::new(tr("Copy the last errors")).icon(icons::COPY).variant(Variant::Ghost).size(Size::Sm).id_salt("app-log-copy");
    let width = folder.desired_width(ui) + 8.0 + copy.desired_width(ui);
    let about = tr("When and where something went wrong inside the app, with its error codes. No names, no messages, no sign-in details. It stays on this computer, two weeks at most.");
    widgets::field(ui, tr("Error log"), Some(about), width, |bu| {
        bu.spacing_mut().item_spacing = vec2(8.0, 0.0);
        // Right to left: the folder at the far right, as the notices' file below.
        if folder.show(bu).clicked() {
            let dir = orbiters_core::app_log::folder(logs);
            let working = super::Working::begin();
            std::thread::Builder::new().name("open-app-log".into()).spawn(move || {
                let _working = working;
                (|| -> anyhow::Result<()> {
                    std::fs::create_dir_all(&dir)?;
                    crate::controller::open_path(&dir)
                })().or_log("the log's folder could not be opened");
            }).or_log("the thread to open the log's folder could not be started");
        }
        if copy.show(bu).clicked() {
            let logs = logs.to_path_buf();
            let ctx = bu.ctx().clone();
            let empty = tr("No error in the app's log.").to_string();
            let working = super::Working::begin();
            std::thread::Builder::new().name("copy-app-log".into()).spawn(move || {
                let _working = working;
                let lines = orbiters_core::app_log::last_errors(&logs, APP_LOG_COPIED);
                ctx.copy_text(if lines.is_empty() { empty } else { lines.join("\n") });
                ctx.request_repaint();
            }).or_log("the thread to copy the log could not be started");
        }
    });
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
