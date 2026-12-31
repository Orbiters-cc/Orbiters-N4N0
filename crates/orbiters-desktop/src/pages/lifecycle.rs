//! Unified desktop page cache lifecycle and background resource shedding.
//!
//! Two complementary reclamation tiers keep an open desktop window lean without visual glitches or
//! closing the window behind the user's back:
//! 1. **Off-page dwell eviction ([`UNSEEN_FOR`])**: after leaving a page for 15 s (on Windows, macOS,
//!    and Linux), release its decoded GPU textures, background picture loader threads, 3D preview
//!    scenes, and transient buffers. Disk caches (`thumbs-v2`, `thumb_cache`, `profile_pictures`)
//!    make re-entering the page fast.
//! 2. **Hidden / In-VR background shedding ([`HIDDEN_SHED_FOR`] / [`BACKGROUND_SHED_FOR`])**: when
//!    the window is minimized, occluded (`!window_shown`), or unfocused while VRChat/SteamVR is
//!    running (and, in a window still on screen, no modal/editor/studio/video is held), release *all* decoded page
//!    textures (including the active page), global `worlds::at_once` textures,
//!    and `orbiters_ui` blur/background offscreen render targets — then destroy freed `wgpu`
//!    textures immediately and compact the process heap on Windows.

use crate::pages::Page;
use egui::TextureId;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// How long an inactive page keeps its decoded textures and 3D views before releasing them.
pub const UNSEEN_FOR: Duration = Duration::from_secs(15);
/// Aggressive off-page dwell timeout in Optimized mode.
pub const UNSEEN_FOR_OPTIMIZED: Duration = Duration::from_secs(3);

/// How long a minimized or occluded window waits before shedding all decoded textures and offscreen GPU targets.
pub const HIDDEN_SHED_FOR: Duration = Duration::from_secs(2);

/// How long an unfocused window waits while VRChat or SteamVR is running before shedding all decoded textures
/// and offscreen GPU targets.
pub const BACKGROUND_SHED_FOR: Duration = Duration::from_secs(15);
/// Aggressive unfocused-in-VR shedding timeout in Optimized mode.
pub const BACKGROUND_SHED_FOR_OPTIMIZED: Duration = Duration::from_secs(3);

/// GPU offscreen target reclamation mode passed to [`reclaim_gpu_and_heap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuShed {
    /// Only free egui textures that were dropped (no offscreen blur/background flush).
    TexturesOnly,
    /// Release blur/background targets not painted on `pass` (e.g. after switching pages or leaving Appearance).
    Unused(u64),
    /// Release all blur and background offscreen targets (window minimized, occluded, or unfocused in VR).
    All,
}

/// Current window visibility/focus context observed by [`CacheTracker`].
#[derive(Clone, Copy, Debug)]
pub struct WindowContext {
    pub page: Page,
    pub subpage_key: u64,
    pub in_appearance: bool,
    pub minimized: bool,
    pub window_shown: bool,
    pub focused: bool,
    pub vr_active: bool,
    /// True when a window that is still on screen should not shed active-page textures (e.g. a modal dialog, video/3D
    /// viewer, or photoshoot studio is open). A hidden one sheds all the same: what is open keeps its own (each page's
    /// `holds`), and a project's panel over a narrow window, a friend's card or a dialog left open kept every page's, for hours.
    pub foreground_held: bool,
}

/// What a page or app-wide cache needs to report/release on dwell or background shedding.
pub struct Pages<'a> {
    pub home: &'a mut super::home::State,
    pub projects: &'a mut super::projects::State,
    pub sessions: &'a mut super::sessions::State,
    pub history: &'a mut super::history::State,
    pub events: &'a mut super::events::State,
    pub settings: &'a mut super::settings::State,
    pub automation: &'a mut super::automation::State,
    pub chat: &'a mut crate::chat_bar::ChatBar,
    pub gun_pictures: &'a mut Option<crate::worlds::Pictures>,
    pub gun_active: bool,
}

/// Summary of what a single [`CacheTracker::tick`] reclaimed (used for diagnostics and tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reclaimed {
    pub pages_shed: usize,
    pub background_shed: bool,
    pub appearance_left: bool,
    pub textures_freed: usize,
    pub gpu_targets_freed: usize,
}

/// Tracks off-page dwell timers and hidden/in-VR background shedding across all desktop pages.
#[derive(Default)]
pub struct CacheTracker {
    /// Per-page unseen start timestamp (indexed by [`page_slot`]).
    unseen_since: [Option<Instant>; 8],
    /// Separate timer for the Sessions 3D splats viewer so returning to Sessions resets it cleanly.
    view_unseen_since: Option<Instant>,
    /// Separate timer for closed Public Avatars state inside Home (drops catalog + textures even while staying on Home).
    avatars_unseen_since: Option<Instant>,
    /// Timer for `App.gun_pictures` once no notification card needs it.
    gun_unseen_since: Option<Instant>,
    /// When the window entered a hidden (minimized/occluded) or unfocused-in-VR state.
    background_since: Option<Instant>,
    /// True once full background shedding has already run for the current hidden/in-VR episode.
    background_shed_done: bool,
    /// Whether the window was hidden at the last look: what it keeps while it is only not in use goes once it is.
    was_hidden: bool,
    /// Tracks whether Settings › Appearance was active so leaving it drops preview scenes immediately.
    was_appearance: bool,
    /// Tracks the last active page so switching pages drops unused blur/background targets immediately.
    last_page: Option<Page>,
    /// Tracks the last active sub-page key (e.g. Home Music -> Home) so unused blur bands drop immediately.
    last_subpage_key: Option<u64>,
    /// Pass number on which a newly entered page/sub-page paints: on the next frame (`pass > prune_pass`),
    /// prune any offscreen blur/background targets whose `seen < prune_pass`.
    stale_ui_prune_pass: Option<u64>,
    /// When the nearest of these timers ends.
    wake_at: Option<Instant>,
}

fn page_slot(page: Page) -> usize {
    match page {
        Page::Home => 0,
        Page::Projects => 1,
        Page::Social => 2,
        Page::Sessions => 3,
        Page::History => 4,
        Page::Events => 5,
        Page::Automation => 6,
        Page::Settings => 7,
    }
}

impl CacheTracker {
    /// True when a page/sub-page switch queued a deferred offscreen blur/background prune for the next pass.
    pub fn has_pending_prune(&self) -> bool {
        self.stale_ui_prune_pass.is_some()
    }

    /// Asks again for the pass the nearest timer needs, on a pass that did not look at the timers. egui forgets a wait once a
    /// pass begins, and does not take one while a sooner pass is owed: that sooner pass was then the last, and a window
    /// minimized in the middle of a movement kept everything.
    pub fn keep_waiting(&self, ctx: &egui::Context, now: Instant) {
        if let Some(at) = self.wake_at {
            ctx.request_repaint_after(at.saturating_duration_since(now).max(Duration::from_millis(50)));
        }
    }

    /// Evaluates dwell and background shedding timers at `now`, drops eligible caches, frees dropped GPU
    /// textures immediately (even when minimized/occluded), and schedules the next wakeup if timers are active.
    pub fn tick(
        &mut self,
        ctx: &egui::Context,
        now: Instant,
        win: WindowContext,
        pages: &mut Pages<'_>,
        gpu: Option<&crate::gpu::Handles>,
    ) -> Reclaimed {
        let mut out = Reclaimed::default();
        let mut wake: Option<Duration> = None;
        let mut schedule = |wait: Duration| {
            let wait = wait + Duration::from_millis(50);
            wake = Some(wake.map_or(wait, |w| w.min(wait)));
        };

        // Snapshot currently allocated egui texture IDs lazily only if we actually release something.
        let mut before_tex: Option<HashSet<TextureId>> = None;
        let snapshot_before = |slot: &mut Option<HashSet<TextureId>>| {
            if slot.is_none() {
                *slot = Some(ctx.tex_manager().read().allocated().map(|(id, _)| *id).collect());
            }
        };

        // Leaving Settings › Appearance drops its 9 background preview scenes and font specimens immediately.
        let pass = ctx.cumulative_pass_nr();
        let page_switched = self.last_page.is_some_and(|prev| prev != win.page);
        let subpage_switched = self.last_subpage_key.is_some_and(|prev| prev != win.subpage_key);
        self.last_page = Some(win.page);
        self.last_subpage_key = Some(win.subpage_key);
        let in_appearance = win.page == Page::Settings && win.in_appearance;
        if self.was_appearance && !in_appearance {
            snapshot_before(&mut before_tex);
            if pages.settings.let_go_of_unseen_cache() {
                out.pages_shed += 1;
            }
            out.appearance_left = true;
        }
        self.was_appearance = in_appearance;
        let mut prune_unused_min_pass: Option<u64> = None;
        if let Some(target_pass) = self.stale_ui_prune_pass {
            if pass > target_pass {
                self.stale_ui_prune_pass = None;
                prune_unused_min_pass = Some(target_pass);
                snapshot_before(&mut before_tex);
            }
        }
        if page_switched || subpage_switched || out.appearance_left {
            snapshot_before(&mut before_tex);
            if gpu.is_some() {
                // This frame paints the newly active page/sub-page on `pass`; one follow-up pass prunes any
                // blur bands or preview scenes left over from the page/sub-page we just exited.
                self.stale_ui_prune_pass = Some(pass);
                schedule(Duration::from_millis(200));
            }
        }

        // 1. Background / hidden shedding: minimized, occluded (!window_shown), or unfocused while VRChat/SteamVR runs.
        let optimized = orbiters_ui::is_optimized();
        let unseen_for = if optimized { UNSEEN_FOR_OPTIMIZED } else { UNSEEN_FOR };
        let hidden = win.minimized || !win.window_shown;
        let in_vr_unfocused = !win.focused && win.vr_active;
        let background_limit = if hidden {
            Some(HIDDEN_SHED_FOR)
        } else if in_vr_unfocused {
            Some(if optimized { BACKGROUND_SHED_FOR_OPTIMIZED } else { BACKGROUND_SHED_FOR })
        } else {
            None
        };

        if hidden && !self.was_hidden {
            (self.background_since, self.background_shed_done) = (None, false);
        }
        self.was_hidden = hidden;
        if let Some(limit) = background_limit {
            if !self.background_shed_done && (hidden || !win.foreground_held) {
                let away = now.saturating_duration_since(*self.background_since.get_or_insert(now));
                if away >= limit {
                    snapshot_before(&mut before_tex);
                    out.pages_shed += shed_all_pages(ctx, pages, !hidden && win.page == Page::Home);
                    out.background_shed = true;
                    // (Beside a game the window is still seen, and these with it.)
                    out.pages_shed += if hidden { usize::from(pages.chat.let_go_of_pictures()) + usize::from(pages.automation.store.let_go_of_pictures()) } else { 0 };
                    self.background_shed_done = true;
                    self.unseen_since = [None; 8];
                    self.gun_unseen_since = None;
                } else {
                    schedule(limit - away);
                }
            }
        } else {
            self.background_since = None;
            self.background_shed_done = false;
        }

        // 2. Per-page off-page dwell eviction (Windows, macOS, Linux).
        // Sessions 3D splats viewer (also honors UNSEEN_FOR independently of background state).
        if win.page == Page::Sessions || !pages.sessions.has_view() {
            self.view_unseen_since = None;
        } else {
            let away = now.saturating_duration_since(*self.view_unseen_since.get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.sessions.let_go_of_unseen_view() {
                    self.view_unseen_since = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // Closed Public Avatars state (inside Home): drop its catalog + textures after unseen_for even when staying on Home.
        if !pages.home.has_closed_avatars() {
            self.avatars_unseen_since = None;
        } else {
            let away = now.saturating_duration_since(*self.avatars_unseen_since.get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.home.drop_closed_avatars() {
                    self.avatars_unseen_since = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // Home & friends list (Social shares Home's friends column, Automation its people's pictures: kept while on them).
        let shows_friends = matches!(win.page, Page::Home | Page::Social | Page::Automation);
        let include_friends = !shows_friends;
        let home_slot = page_slot(Page::Home);
        if win.page == Page::Home || !pages.home.has_unseen_cache(include_friends) {
            self.unseen_since[home_slot] = None;
        } else {
            let away = now.saturating_duration_since(*self.unseen_since[home_slot].get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.home.let_go_of_unseen_cache(include_friends, false) {
                    self.unseen_since[home_slot] = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // Unity Projects.
        let proj_slot = page_slot(Page::Projects);
        if win.page == Page::Projects || !pages.projects.has_unseen_textures() {
            self.unseen_since[proj_slot] = None;
        } else {
            let away = now.saturating_duration_since(*self.unseen_since[proj_slot].get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.projects.let_go_of_unseen_textures() {
                    self.unseen_since[proj_slot] = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // Photos & captures (Sessions + Gallery).
        let sess_slot = page_slot(Page::Sessions);
        if win.page == Page::Sessions || !pages.sessions.has_unseen_cache() {
            self.unseen_since[sess_slot] = None;
        } else {
            let away = now.saturating_duration_since(*self.unseen_since[sess_slot].get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.sessions.let_go_of_unseen_cache() {
                    self.unseen_since[sess_slot] = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // History (Worlds + Videos).
        let hist_slot = page_slot(Page::History);
        if win.page == Page::History || !pages.history.has_unseen_cache() {
            self.unseen_since[hist_slot] = None;
        } else {
            let away = now.saturating_duration_since(*self.unseen_since[hist_slot].get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.history.let_go_of_unseen_cache() {
                    self.unseen_since[hist_slot] = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // Events.
        let ev_slot = page_slot(Page::Events);
        if win.page == Page::Events || !pages.events.has_unseen_cache() {
            self.unseen_since[ev_slot] = None;
        } else {
            let away = now.saturating_duration_since(*self.unseen_since[ev_slot].get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.events.let_go_of_unseen_cache() {
                    self.unseen_since[ev_slot] = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // Settings.
        let set_slot = page_slot(Page::Settings);
        if win.page == Page::Settings || !pages.settings.has_unseen_cache() {
            self.unseen_since[set_slot] = None;
        } else {
            let away = now.saturating_duration_since(*self.unseen_since[set_slot].get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.settings.let_go_of_unseen_cache() {
                    self.unseen_since[set_slot] = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // Shared notification/card picture loader (`App.gun_pictures`).
        if pages.gun_active || pages.gun_pictures.is_none() {
            self.gun_unseen_since = None;
        } else {
            let away = now.saturating_duration_since(*self.gun_unseen_since.get_or_insert(now));
            if away >= unseen_for {
                snapshot_before(&mut before_tex);
                if pages.gun_pictures.take().is_some() {
                    self.gun_unseen_since = None;
                    out.pages_shed += 1;
                }
            } else {
                schedule(unseen_for - away);
            }
        }

        // 3. Reclaim dropped GPU textures, offscreen blur/background targets, and compact process heap.
        let gpu_shed = if out.background_shed {
            self.stale_ui_prune_pass = None;
            GpuShed::All
        } else if let Some(min_pass) = prune_unused_min_pass {
            GpuShed::Unused(min_pass)
        } else if out.appearance_left || page_switched || subpage_switched || out.pages_shed > 0 {
            GpuShed::Unused(pass)
        } else {
            GpuShed::TexturesOnly
        };

        if let Some(before) = before_tex {
            let (tex_freed, targets_freed) = reclaim_gpu_and_heap(ctx, gpu, &before, gpu_shed);
            out.textures_freed = tex_freed;
            out.gpu_targets_freed = targets_freed;
        }

        self.wake_at = wake.map(|wait| now + wait);
        if let Some(wait) = wake {
            ctx.request_repaint_after(wait);
        }
        out
    }

    /// Immediately drops unused offscreen blur/background targets on a page change (called from `App::set_page`).
    pub fn on_page_change(&mut self, ctx: &egui::Context, gpu: Option<&crate::gpu::Handles>) {
        if let Some(gpu) = gpu {
            let freed = gpu.shed_unused_ui_targets(ctx.cumulative_pass_nr());
            if freed > 0 {
                let _ = gpu.device.poll(eframe::wgpu::PollType::Poll);
            }
        }
    }
}

/// Drops decoded textures across every page and the global `worlds::at_once` cache (when safe: open dialogs,
/// editors, studios, and active viewers keep their own state).
/// `home_seen`: the window still shows Home, beside a game.
fn shed_all_pages(ctx: &egui::Context, pages: &mut Pages<'_>, home_seen: bool) -> usize {
    let mut shed = 0;
    if pages.home.let_go_of_unseen_cache(true, home_seen) {
        shed += 1;
    }
    if pages.projects.rest_unseen() {
        shed += 1;
    }
    if pages.sessions.let_go_of_unseen_cache() {
        shed += 1;
    }
    if pages.history.let_go_of_unseen_cache() {
        shed += 1;
    }
    if pages.events.let_go_of_unseen_cache() {
        shed += 1;
    }
    if pages.settings.let_go_of_unseen_cache() {
        shed += 1;
    }
    if !pages.gun_active && pages.gun_pictures.take().is_some() {
        shed += 1;
    }
    if crate::worlds::at_once::clear_for(ctx) > 0 {
        shed += 1;
    }
    shed
}

/// Immediately destroys any `egui` textures that disappeared between `before` and now in `egui_wgpu::Renderer`,
/// sheds offscreen blur/background targets according to `mode`, polls the GPU device so freed memory blocks return
/// promptly, and compacts the Win32 process heap after real frees.
pub fn reclaim_gpu_and_heap(
    ctx: &egui::Context,
    gpu: Option<&crate::gpu::Handles>,
    before: &HashSet<TextureId>,
    mode: GpuShed,
) -> (usize, usize) {
    let still: HashSet<TextureId> = ctx.tex_manager().read().allocated().map(|(id, _)| *id).collect();
    let dropped: Vec<TextureId> = before.difference(&still).copied().collect();
    let tex_count = dropped.len();
    let mut targets_freed = 0;

    if let Some(gpu) = gpu {
        if !dropped.is_empty() {
            gpu.free_dropped_textures(&dropped);
        }
        targets_freed = match mode {
            GpuShed::TexturesOnly => 0,
            GpuShed::Unused(pass) => gpu.shed_unused_ui_targets(pass),
            GpuShed::All => {
                orbiters_ui::surface::shed(ctx);
                gpu.shed_all_ui_targets()
            }
        };
        // Whatever went: a 3D preview's pictures are none of egui's, and a hidden window draws no frame that would give them back.
        let _ = gpu.device.poll(eframe::wgpu::PollType::Poll);
    }

    if tex_count > 0 || targets_freed > 0 {
        compact_process_heap();
    }
    (tex_count, targets_freed)
}

/// Compacts truly freed blocks in the Win32 default process heap (does NOT cheat with `EmptyWorkingSet`).
#[cfg(windows)]
fn compact_process_heap() {
    unsafe extern "system" {
        fn GetProcessHeap() -> *mut std::ffi::c_void;
        fn HeapCompact(h_heap: *mut std::ffi::c_void, dw_flags: u32) -> usize;
    }
    // SAFETY: GetProcessHeap returns the current process's default heap handle; HeapCompact with flags=0
    // safely coalesces adjacent free blocks and decommits unused pages.
    unsafe {
        let heap = GetProcessHeap();
        if !heap.is_null() {
            let _ = HeapCompact(heap, 0);
        }
    }
}

#[cfg(not(windows))]
fn compact_process_heap() {}
