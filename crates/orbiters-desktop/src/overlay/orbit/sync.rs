//! Snapshot synchronisation, facts building, social/menu/assistant turns, and spring stepping.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::backend::Ctl;
#[allow(unused_imports)]
use crate::menu_host::MenuHost;
#[allow(unused_imports)]
use crate::overlay::menu_retro;
#[allow(unused_imports)]
use crate::overlay::menu_ui::View;
#[allow(unused_imports)]
use crate::overlay::Canvas;
#[allow(unused_imports)]
use crate::state::{CaptureState, Snapshot};
#[allow(unused_imports)]
use egui::{pos2, vec2, ColorImage, Pos2, TextureHandle, TextureId, TextureOptions, Vec2};
#[allow(unused_imports)]
use orbiters_core::locks::*;
#[allow(unused_imports)]
use orbiters_core::settings::MenuLook;
#[allow(unused_imports)]
use orbiters_i18n::{mark, tr, tr_ctx};
#[allow(unused_imports)]
use orbiters_n4n0_core::menu::layout;
#[allow(unused_imports)]
use orbiters_n4n0_core::menu::{Effect, Page, PlayingVolume, Target, TIMERS};
#[allow(unused_imports)]
use panels::{Action, Facts, Item, Recent, Sheet};
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use std::path::PathBuf;
#[allow(unused_imports)]
use std::time::{Duration, Instant};
#[allow(unused_imports)]
use zones::{Around, Group, Placed, Zone};

impl Panels {
    /// Whether the laser is on the page over the camera: the stick scrolls it then.
    pub fn web_pointed(&self) -> bool {
        self.web.as_ref().is_some_and(camera_web::CameraWeb::pointed)
    }

    pub fn follow(&mut self, snap: &Snapshot, library: u64) {
        self.note_screen();
        // Amortize invalidated cache destruction: one picture pair per input turn.
        drop(self.stage.retired.pop());
        // The share buttons: another picture closes the last one's question and chooser; friends arriving.
        if self.share.follow(snap) {
            self.camera_dirty();
        }
        self.follow_share_here(snap);
        // A code found beside the camera: its page opens over the camera, once for each scan, and the camera stops looking (Enzo, F17).
        if let crate::controller::camera_tools::Qr::Found { url } = &snap.camera_tools.qr {
            if self.web_for != Some(snap.camera_tools.qr_generation) {
                self.web_for = Some(snap.camera_tools.qr_generation);
                if self.facts.desktop {
                    // On the desktop there is no room over the camera, whose picture nothing may cover (L-desk-camera): the page opens in the person's browser,
                    // as any link does on a computer.
                    self.open_in_browser(url);
                } else if self.web.as_ref().is_some_and(|web| web.asked == *url && !web.failed()) {
                    // The same code read again while its page is open: that page stays as it is.
                    crate::overlay::vr_log::line(&format!("camera page: {} read again, its page kept", panels::web_host(url))); // i18n: not shown (a log's line)
                    self.web_from_view = false;
                } else {
                    self.open_web(url);
                }
                self.backend.camera_qr(false);
                self.camera_dirty();
            }
        }
        // VRChat's camera closed: its page goes with it (one opened from the view has nothing to do with the camera).
        if self.web.is_some() && !self.web_from_view && snap.camera_open_said == Some(false) {
            self.close_web();
            self.camera_dirty();
        }
        self.keep_spare_web(snap);
        if self.web.as_mut().is_some_and(camera_web::CameraWeb::turn) {
            for panel in self.list.iter_mut().filter(|p| matches!(p.zone, Zone::CameraWeb | Zone::CameraWebBar)) {
                panel.dirty = true;
            }
        }
        // The demo avatar put on: said for a moment.
        if (snap.camera_tools.demo == crate::controller::camera_tools::Demo::Done) != self.demo_done.is_some() {
            self.demo_done = (snap.camera_tools.demo == crate::controller::camera_tools::Demo::Done).then(Instant::now);
        }
        // A recording that is no longer running needs its Stop no more.
        if self.stop_asked.is_some() && matches!(snap.capture.state, CaptureState::Idle) {
            self.stop_asked = None;
        }
        // The volume's level, held or let go: the app's volume (the computer's where apps have none), shown at once.
        if let Some(percent) = self.volume_late.take() {
            let host = &mut self.stage.host;
            if let Some(effect) = host.menu.set_playing_volume(percent) {
                self.volume_sent = Some((percent, Instant::now()));
                host.effects(vec![effect], snap, &self.backend);
            }
        }
        // Along what plays, now it was let go.
        if let Some(fraction) = self.seek_late.take() {
            let host = &mut self.stage.host;
            if let Some(of) = host.menu.media.as_ref().and_then(|m| m.duration) {
                let seconds = (fraction * of as f32) as u32;
                self.seek_asked = Some((seconds, Instant::now()));
                host.effects(vec![Effect::Media(orbiters_n4n0_core::menu::MediaCommand::Seek(seconds))], snap, &self.backend);
            }
        }
        // What is chosen in Settings: from now on, all of it painted again. A colour held on the bar is what shows until it is let go.
        crate::language::follow(&snap.settings);
        ground::follow_settings(&snap.settings);
        let generation = ground::generation();
        if self.hue_held.is_none() {
            let orbit = crate::appearance::orbit(&snap.settings);
            let output_name = snap.settings.vr_audio.output.as_ref().map(|e| e.name.as_str());
            let chosen_lang = crate::language::chosen(&snap.settings);
            let cur_lang = orbiters_i18n::language();
            let drawn_in = crate::appearance::drawn_in();
            let style_same = self.style_seen.as_ref().is_some_and(|seen| {
                seen.0 == orbit
                    && seen.1.as_deref() == output_name
                    && seen.2 == chosen_lang
                    && seen.3 == cur_lang
                    && seen.4 == drawn_in
                    && seen.5 == generation
            });
            if !style_same {
                panels::set_style(&orbit);
                // A frame of the background's opening (Best look): only the sheets lie on it, they alone are painted again.
                let frame_only = ground::opening_frame(generation)
                    && self.style_seen.as_ref().is_some_and(|seen| {
                        seen.0 == orbit
                            && seen.1.as_deref() == output_name
                            && seen.2 == chosen_lang
                            && seen.3 == cur_lang
                            && seen.4 == drawn_in
                    });
                self.style_seen = Some((orbit, output_name.map(str::to_owned), chosen_lang, cur_lang, drawn_in, generation));
                if frame_only {
                    self.paint_sheets_again();
                } else {
                    self.paint_all_again();
                }
            }
        }
        // The calibration check's switch, turned off by itself after its two minutes, and the timings' switch, turned in the window: the
        // sheet shows them at once.
        if (self.facts.calibration_check, self.facts.splat_timings) != (snap.settings.calibration_check, snap.settings.splat_timings) {
            self.facts.calibration_check = snap.settings.calibration_check;
            self.facts.splat_timings = snap.settings.splat_timings;
            if self.facts.sheet == Some(Sheet::Settings) {
                self.paint_sheets_again();
            }
        }
        if let Some(listed) = self.audio_outputs_coming.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.audio_outputs = listed;
            self.audio_outputs_coming = None;
        }
        // A world's capture turning on its side panel: the same.
        if self.open.is_none() || self.facts.sheet != Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.stop_live();
            }
        }
        self.run_pending(snap);
        if self.open.is_none() {
            return;
        }
        self.elastic = !snap.settings.reduce_motion;
        if let Some(clip) = &mut self.clip {
            if self.hidden || self.facts.sheet != Some(Sheet::Pictures) || self.facts.opened.is_none() {
                self.stop_clip();
            } else if clip.poll() {
                self.dirty_takeover();
            }
        }
        // A capture turning on a sheet: it goes when the sheet does, and all it holds goes with it.
        if self.sheet_view.is_some() && (self.open.is_none() || self.facts.opened.is_none() || self.facts.sheet != Some(Sheet::Pictures)) {
            self.stop_sheet_view();
        }
        if let Some(view) = &self.sheet_view {
            let state = (view.state(), view.sharpening());
            let frame = view.take_frame();
            if frame.is_some() || self.view_state.as_ref() != Some(&state) {
                self.view_frame = frame.or(self.view_frame.take());
                self.view_state = Some(state);
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
        }
        self.turn_closing_page(snap);
        // All tools shows the newest of them too.
        let in_gallery = matches!(self.facts.sheet, Some(Sheet::Pictures | Sheet::All));
        let mut recents_came = false;
        if in_gallery {
            let pick_rule = (self.facts.sheet == Some(Sheet::Pictures) && self.social_picking).then(|| self.social_pick_rule(snap));
            let gallery_navigation_changed = self.recents.arranged.as_ref().is_some_and(|(filter, _, _, set, picking)| *filter != self.facts.gallery_filter || set != &self.recents.set || *picking != pick_rule);
            // A picture or video saved: the folders are looked at again and the list read again, once their changes have gone quiet (batch 1213).
            let videos = orbiters_video::can_play().then_some(snap.settings.video.dir.as_path());
            if self.recents.lister.is_none() {
                let watch_same = self.media_watched.as_ref().is_some_and(|(pf, v)| {
                    pf.as_slice() == snap.settings.picture_folders.as_slice() && v.as_deref() == videos
                });
                if !watch_same {
                    // Other folders: what was listed of the old ones (or is being listed) goes, and the new ones are walked and listed
                    // now, not at an unrelated change (Astra 1214 SOC-07).
                    if self.media_watched.is_some() {
                        crate::worlds::rescan_pictures_started(&snap.settings.picture_folders);
                    }
                    self.media_watched = Some((snap.settings.picture_folders.clone(), videos.map(std::path::Path::to_path_buf)));
                    let mut watched = orbiters_core::visited::screenshot_dirs_with(&snap.settings.picture_folders);
                    watched.extend(videos.map(std::path::Path::to_path_buf));
                    crate::worlds::watch_media(watched.clone());
                    self.media_folders = watched;
                }
            }
            if self.media_news.due(crate::worlds::media_notices(&self.media_folders), true, Instant::now()) && (self.recents.lister.is_some() || crate::worlds::rescan_pictures_started(&snap.settings.picture_folders)) {
                wake(|| format!("media folders told of a change (notices {:?})", crate::worlds::media_notices(&self.media_folders))); // i18n: not shown (a test's note of what woke the panels)
                self.media_news.looked();
                self.recents.seen = None;
            }
            let listed = self.recents.follow((library, crate::worlds::picture_revision()), &snap.settings.sessions_dir, &snap.settings.picture_folders, videos);
            if listed {
                wake(|| format!("gallery list read again: {} items (library {library}, picture revision {})", self.recents.loaded.len(), crate::worlds::picture_revision())); // i18n: not shown (a test's note of what woke the panels)
            }
            // An open set's heading follows its place's name, when the list read again has another for it.
            if listed && self.facts.gallery_set.is_some() {
                if let Some(named) = self.recents.set.as_deref().map(shown_title) {
                    self.facts.gallery_set = Some(named);
                }
            }
            let arranged = self.recents.arrange(self.facts.gallery_filter, snap.settings.photos_layout, pick_rule);
            if arranged {
                wake(|| "gallery arranged again".to_string()); // i18n: not shown (a test's note of what woke the panels)
            }
            if listed || arranged {
                let old_gallery = self.facts.recent.clone();
                self.pictures_window = None;
                self.recent_words_cache = None;
                if self.facts.sheet == Some(Sheet::Pictures) {
                    let index = |n: usize| old_gallery.get(n).and_then(|old| self.recents.shown.iter().position(|new| new.dir == old.dir));
                    let action = |action: Action| panels::remap_gallery_action(&old_gallery, &self.recents.shown, action);
                    if let Some(panel) = self.takeover.as_mut() {
                        for item in &mut panel.items { item.action = action(item.action); }
                    }
                    self.pressed_late = self.pressed_late.map(action);
                    if let Some(drag) = self.drag.as_mut() { drag.action = drag.action.map(action); }
                    self.facts.opened = self.facts.opened.and_then(index);
                }
                if self.facts.sheet == Some(Sheet::Pictures) && !gallery_navigation_changed {
                    let before = self.facts.gallery_scroll;
                    if let Some(after) = panels::anchored_scroll(&old_gallery, &self.recents.shown, before) {
                        self.facts.gallery_scroll = after;
                        self.gallery_to += after - before;
                        if let Some(drag) = self.drag.as_mut() { drag.scroll += after - before; if let Some((_, scroll)) = drag.last.as_mut() { *scroll += after - before; } }
                    }
                }
                for panel in &mut self.list {
                    panel.dirty = true;
                }
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
        }
        // A capture asked for by its name, once it is listed; and one open on the sheet since before its 3D was there: it turns now, in its place.
        self.follow_to_show(snap);
        if self.facts.desktop && self.sheet_view.is_none() && self.facts.sheet == Some(Sheet::Pictures) {
            if let Some(n) = self.facts.opened.filter(|n| self.recents.tile(*n).is_some_and(|r| r.kind() == panels::RecentKind::Capture)) {
                self.open_tile(n, snap);
            }
        }
        self.follow_note(snap);
        // The gallery's pictures: those it shows and the next few, and it lets go of those far behind.
        if self.recents.pictures_came() {
            recents_came = true;
            wake(|| "gallery pictures came".to_string()); // i18n: not shown (a test's note of what woke the panels)
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        let turned = std::mem::replace(&mut self.pictures_sheet, self.facts.sheet) != self.facts.sheet;
        if self.facts.sheet == Some(Sheet::All) {
            self.pictures_window = None;
            self.recents.keep_the_newest();
        } else if self.facts.sheet != Some(Sheet::Pictures) {
            self.pictures_window = None;
            // Its pictures do not stay in memory once it is left, but those it opens with.
            if !self.recents.asked.is_empty() {
                self.recents.rest();
            }
            // The page left lets go of its pictures' textures once, as the next one comes. Never at each turn: what the page now
            // up shows (faces, a video's still) is drawn by the same textures, and a page drawn again for the pointer alone kept
            // the numbers of those let go, so every face went blank under the laser (batch 1235, row 14).
            if turned {
                let art = self.art.as_ref().map(|a| a.0.clone());
                if let Some(panel) = self.takeover.as_mut() {
                    let before = panel.pictures.len();
                    panel.pictures.retain(|k, _| art.as_ref() == Some(k));
                    panel.dirty |= panel.pictures.len() != before;
                }
            }
        } else if let Some(panel) = self.takeover.as_mut() {
            let shown = || panel.items.iter().filter_map(|i| if let panels::Look::Capture(n) | panels::Look::BigPicture(n) = i.look { Some(n) } else { None });
            if let (Some(first), Some(last)) = (shown().min(), shown().max()) {
                let win = (first, last, self.recents.loaded.len());
                if self.pictures_window != Some(win) || recents_came {
                    self.pictures_window = Some(win);
                    self.recents.ask(first, last + 6);
                    self.recents.keep_with_top(first.saturating_sub(36), last + 36);
                    let here: std::collections::HashSet<String> = self.recents.asked.iter().filter_map(|i| self.recents.loaded.get(*i)).filter(|r| r.image.is_some()).map(|r| r.key.to_string_lossy().to_string()).collect();
                    let art = self.art.as_ref().map(|a| a.0.as_str());
                    let large = self.recents.big.as_ref().and_then(|b| if let crate::worlds::Picture::Shot { path, .. } = &b.0 { Some(format!("large {}", path.display())) } else { None }); // i18n: not shown (a key of the picture cache)
                    panel.pictures.retain(|k, _| here.contains(k) || art == Some(k.as_str()) || large.as_deref() == Some(k.as_str()));
                }
            }
        }
        // N4N0's menu is what plays and its controls go through: open, drawn or not.
        if !self.stage.host.menu.open {
            self.stage.host.open(snap);
        }
        self.stage.host.follow(snap);
        self.stage.host.follow_media();
        // What plays's picture, for the panels' own textures.
        let key = self.stage.host.menu.media.as_ref().and_then(|m| m.art.clone());
        if self.art.as_ref().map(|(k, _)| k) != key.as_ref() {
            let had_art = self.art.is_some();
            self.art = key.and_then(|k| self.stage.host.image(&k).map(|i| (k, i)));
            // Removing a picture changes what is drawn too. While a new picture is unavailable,
            // both sides are empty: do not turn that wait into a repaint on every loop turn.
            if had_art || self.art.is_some() {
                // All tools shows it too: its page was only painted for it because every part was painted every turn (see `facts_of`'s gallery).
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
        }
        if self.keep_pose_held.is_some_and(|(on, at)| on == snap.settings.n4n0.keep_pose() || at.elapsed() >= ASSISTANT_HELD_FOR) {
            self.keep_pose_held = None;
        }
        // Refresh cached Free space chip bytes only when a background measure/clean completes (never per frame).
        if self.takeover.is_some() && crate::controller::vrchat_cache::HERE {
            // The chip and the Free space page show Quick clean's sizes: measured again while the menus show (batch 1215).
            static ASKED_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let now = crate::controller::unix_ms();
            if now.saturating_sub(ASKED_MS.load(std::sync::atomic::Ordering::Relaxed)) >= 2_000 {
                ASKED_MS.store(now, std::sync::atomic::Ordering::Relaxed);
                self.backend.watch_quick_clean();
            }
            let kept = if self.facts.sheet == Some(Sheet::FreeSpace) {
                snap.quick_clean.captures.iter().filter(|c| c.kept).count()
            } else {
                0
            };
            let key = free_space_key(&snap.quick_clean, kept);
            if self.free_space_clean_key != Some(key) || self.free_space_choice_seen.as_ref() != Some(&snap.settings.quick_clean_choice) {
                self.refresh_free_space_bytes(snap);
            }
        }
        let facts_at = Instant::now();
        let facts = self.facts_of(snap);
        crate::overlay::record_phase(4, facts_at.elapsed());
        if facts != self.facts {
            if facts.sheet == Some(Sheet::Menu)
                && (facts.history != self.facts.history
                    || facts.states_locomotion != self.facts.states_locomotion
                    || facts.deleting_state != self.facts.deleting_state
                    || facts.video_cacher != self.facts.video_cacher
                    || facts.keep_pose != self.facts.keep_pose)
            {
                self.stage.host.dirty = true;
            }
            // Only dirty non-sheet parts (`self.list`: SheetBack, wings, strip, captions) when facts visible
            // outside `Zone::Takeover` changed. Scrolling `Pictures`, `VideoHistory`, `Social`, or editing `FreeSpace`
            // updates only Takeover-exclusive fields. `Zone::SheetCorner` repaints only when its own chips change.
            let (old_facts, scroll_only, list_dirty, corner_dirty) = {
                let mut old = std::mem::replace(&mut self.facts, facts);
                let corner_dirty = [Sheet::FreeSpace, Sheet::Problem].into_iter().any(|s| (old.sheet == Some(s)) != (self.facts.sheet == Some(s)))
                    || old.corner.service != self.facts.corner.service
                    || old.corner.cpu_percent != self.facts.corner.cpu_percent
                    || old.corner.gpu_percent != self.facts.corner.gpu_percent
                    || old.corner.record != self.facts.corner.record
                    || (old.free_space_bytes != self.facts.free_space_bytes
                        && panels::free_space_chip_words(old.free_space_bytes) != panels::free_space_chip_words(self.facts.free_space_bytes))
                    || old.desktop != self.facts.desktop;
                old.gallery_scroll = self.facts.gallery_scroll;
                old.social.list_scroll = self.facts.social.list_scroll;
                old.social.talk_from_end = self.facts.social.talk_from_end;
                let scroll_only = old == self.facts;
                let dirty = if scroll_only {
                    false
                } else {
                    if old.clip != self.facts.clip { old.clip = self.facts.clip.clone(); }
                    if old.recent_words != self.facts.recent_words { old.recent_words = self.facts.recent_words.clone(); }
                    if old.history != self.facts.history { old.history = self.facts.history.clone(); }
                    if old.social.rows != self.facts.social.rows { old.social.rows = self.facts.social.rows.clone(); }
                    if old.free_space != self.facts.free_space { old.free_space = self.facts.free_space.clone(); }
                    // What Orbiters uses is said in the pills over a sheet alone (`panels::corner_floats`): with no sheet open, no part
                    // shows it, and its readings (every second or so) painted every part up again, to the same pixels (b1212: 2-4
                    // passes a second with the Quick Menu's side tiles up, nothing moving).
                    if self.facts.sheet.is_none() {
                        old.corner.cpu_percent = self.facts.corner.cpu_percent;
                        old.corner.gpu_percent = self.facts.corner.gpu_percent;
                    }
                    old != self.facts
                };
                (old, scroll_only, dirty, corner_dirty)
            };
            // Only bump `facts_gen` when non-scroll fields changed so `tessellate_takeover_gpu` can
            // recycle its `Arc<Facts>` in place on pure scroll ticks without deep-cloning 80+ fields.
            if !scroll_only {
                self.facts_gen = self.facts_gen.wrapping_add(1).max(1);
            }
            if list_dirty || corner_dirty {
                wake(|| format!("facts changed: {} (corner {corner_dirty})", changed_facts(&old_facts, &self.facts).join(", "))); // i18n: not shown (a test's note of what woke the panels)
            }
            if list_dirty && !self.list.is_empty() && self.drawn.noted.get().is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
                self.drawn.noted.set(Some(Instant::now()));
                log_info!("orbit: facts changed under up parts: {names}", names = changed_facts(&old_facts, &self.facts).join(", ")); // i18n: not shown (a log's line)
            }
            if list_dirty || corner_dirty {
                for panel in &mut self.list {
                    if panel.zone == Zone::SheetCorner {
                        if corner_dirty {
                            panel.dirty = true;
                        }
                    } else if list_dirty {
                        panel.dirty = true;
                    }
                }
            }
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        self.social_turn(snap);
        // The menu going back to its Home, or to its own More, means back to All tools here: those two pages do not show.
        if self.facts.sheet == Some(Sheet::Menu) && matches!(self.stage.host.menu.page, Page::Home | Page::More) {
            self.open_sheet(Sheet::All, mark("All tools"), snap);
        }
        // YouTube's results are one list here, the rest of it the menu's own pages.
        if self.facts.sheet == Some(Sheet::Menu) && self.stage.host.menu.page == Page::Results {
            self.open_sheet(Sheet::Results, "YouTube", snap);
        } else if self.facts.sheet == Some(Sheet::Results) && self.stage.host.menu.page != Page::Results {
            self.open_sheet(Sheet::Menu, "YouTube", snap);
        }
        if self.facts.sheet == Some(Sheet::Results) {
            let shown = panels::videos_shown(self.facts.gallery_scroll);
            if self.videos_asked != Some(shown.clone()) || self.videos_had != self.stage.host.menu.results.len() {
                self.videos_asked = Some(shown.clone());
                self.videos_had = self.stage.host.menu.results.len();
                let host = &mut self.stage.host;
                let ids: Vec<String> = host.menu.results.iter().skip(shown.start).take(shown.len()).map(|v| v.id.clone()).collect();
                // A deliberate search on an avatar with a player gives the
                // address lookup a head start while the user reads the list.
                if self.worlds_here && snap.n4n0.player && !host.menu.results_for.is_empty() && shown.start == 0 {
                    crate::hand_player::resolve::prepare_results(&ids);
                }
                // Near the end, the next ones: the list has no end while YouTube has more.
                let mut effects = host.menu.results.len().saturating_sub(shown.end).lt(&6).then(|| host.menu.want_more_results()).unwrap_or_default();
                effects.push(orbiters_n4n0_core::menu::Effect::Thumbnails(ids));
                host.effects(effects, snap, &self.backend);
            }
            if let Some(panel) = self.takeover.as_mut() {
                // Their pictures arrive as they do.
                panel.dirty = panel.dirty || self.stage.host.dirty;
            }
        }
        // YouTube's History (REQUEST19 2) and YouTube search's empty-query recent suggestions: its store read while its
        // page shows, the pictures of the rows in view asked for (the menu's own cache, as YouTube's results' are).
        let on_video_history = self.facts.sheet == Some(Sheet::VideoHistory);
        let on_yt_search = self.facts.sheet == Some(Sheet::Menu) && panels::history_sheet::on_search(&self.stage.host.menu);
        if on_video_history || on_yt_search {
            let read = self.history.follow(Instant::now());
            let key = if on_video_history {
                Some(self.history.pictures_wanted_key(self.facts.gallery_scroll))
            } else {
                None
            };
            if read || key.is_none() || self.history_asked_key != key {
                self.history_asked_key = key;
                let wanted = if on_video_history {
                    self.history.pictures_wanted(self.facts.gallery_scroll)
                } else {
                    self.history.recent_pictures_wanted(panels::history_sheet::RECENT_MAX)
                };
                if self.history_asked.as_ref() != Some(&wanted) {
                    self.history_asked = Some(wanted.clone());
                    let host = &mut self.stage.host;
                    host.effects(vec![Effect::Thumbnails(wanted)], snap, &self.backend);
                }
            }
            if read && on_yt_search {
                self.stage.host.dirty = true;
            }
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = panel.dirty || read || self.stage.host.dirty;
            }
        }
        // Public Avatars: its lists read while its page shows, as they come; the search once the typing paused.
        if self.facts.sheet == Some(Sheet::PublicAvatars) {
            let came = self.avatars.follow(Some(&self.backend), snap);
            let favorites = &snap.public_avatars.favorites;
            let user = snap.vrchat_login.user.as_ref().filter(|_| snap.vrchat_login.allowed).map(|u| u.id.as_str());
            if let Some(user) = user {
                if self.avatar_favorites_asked.as_ref().is_none_or(|(who, at)| who != user || at.elapsed() >= Duration::from_secs(300)) {
                    self.avatar_favorites_asked = Some((user.to_owned(), Instant::now()));
                    self.backend.public_avatars(crate::ipc::PublicAvatarsCommand::FavoritesRead { force: false });
                }
                if let Some(said) = favorites.said.as_ref().filter(|r| favorites.user.as_deref() == Some(user) && r.id != self.avatar_favorite_said) {
                    self.avatar_favorite_said = said.id;
                    if !said.failed {
                        self.avatars.favorites_again(&self.backend, snap);
                    }
                }
            } else {
                self.avatar_favorites_asked = None;
            }
            if self.avatars_typing || self.avatar_favorite_page.as_ref().is_some_and(|(id, _)| Some(id.as_str()) != self.avatars.selected_id()) {
                self.avatar_favorite_page = None;
            }
            let waiting = self.avatars.loading() || self.avatars.wake_at().is_some() || self.avatar_pictures.as_ref().is_some_and(|p| p.loading());
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = panel.dirty || came || waiting;
            }
        } else {
            self.avatars_typing = false;
            self.avatar_favorite_page = None;
        }
        // The avatar gun's picker: its lists read while its page shows, as they come.
        if self.facts.sheet == Some(Sheet::AvatarGun) {
            let came = self.gun_store.follow(Some(&self.backend), snap);
            // Pressed here and said back by the settings (or long ago): the settings ring it.
            if self.gun_picked.as_ref().is_some_and(|(id, at)| at.elapsed() > Duration::from_secs(5) || snap.settings.avatar_gun.loaded.as_ref().is_some_and(|l| l.id == *id)) {
                self.gun_picked = None;
            }
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = panel.dirty || came || self.gun_pictures.as_ref().is_some_and(|p| p.loading());
            }
        }
        // The conversation keeps its newest in view as it grows: at each new line, and as an answer arrives, unless the
        // person scrolled up to read.
        if self.n4n0_open() && self.social.scroll_on == panels::SocialList::Talk {
            let foot = panels::social_sheet::talk_max(&self.facts);
            let lines = self.facts.talk_lines.len();
            if self.talk_had != lines || (foot > self.talk_foot && self.gallery_to >= self.talk_foot - 1.0) {
                self.gallery_to = foot;
            }
            (self.talk_had, self.talk_foot) = (lines, foot);
        }
        // An invite that needs Orbiters as a friend first goes on the menu's own page.
        if self.facts.sheet == Some(Sheet::Instances) && self.stage.host.menu.page != Page::Instances {
            // Back from it is Instances again, as it was (batch 1206: it closed the page).
            if self.trail.last() != Some(&Action::Page(Target::Instances)) {
                self.trail.push(Action::Page(Target::Instances));
            }
            self.page_root = Some(self.stage.host.menu.page);
            self.open_sheet(Sheet::Menu, mark("Add Orbiters as a friend"), snap);
        }
        // What a world's star did, said where invites are said (the sheet's head).
        if let Some(said) = snap.world_favorites.said.as_ref().filter(|s| self.facts.sheet == Some(Sheet::Instances) && self.favorite_said.is_none_or(|seen| s.id > seen)) {
            self.favorite_said = Some(said.id);
            self.stage.host.menu.notice = Some(said.words.clone());
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        if let Some(worlds) = self.stage.worlds.as_mut() {
            // A recording with no picture of its own: its world's, once it has come.
            if self.facts.sheet == Some(Sheet::Pictures) {
                let mut came = false;
                for loaded in self.recents.loaded.iter().filter(|r| r.session && !r.has_view && r.asked && r.image.is_none() && !r.world_id.is_empty()) {
                    came |= picture_now(&mut self.gallery_world_pictures, &loaded.world_id, worlds.world_thumbnail(&loaded.world_id));
                }
                if came {
                    if let Some(panel) = self.takeover.as_mut() {
                        panel.dirty = true;
                    }
                }
            }
            if matches!(self.facts.sheet, Some(Sheet::Instances | Sheet::All)) {
                let shown = panels::visits_shown(self.facts.gallery_scroll);
                for visit in self.facts.worlds_visited.iter().skip(shown.start).take(shown.len()) {
                    picture_now(&mut self.visit_pictures, &visit.world_id, worlds.world_thumbnail(&visit.world_id));
                }
            }
            // Shown or not: another tab, the sheet or the menu closed, and what turned on its side panel stops at once, not started again (verify-r15 B2).
            worlds.set_shown(self.open.is_some() && self.facts.sheet == Some(Sheet::Worlds));
            worlds.update_alone(snap, &self.backend);
            if self.facts.sheet == Some(Sheet::Worlds) && !worlds.open {
                self.close_sheet();
            }
        }
    }

    pub(super) fn facts_of(&mut self, snap: &Snapshot) -> Facts {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let progress = |dir: &PathBuf| snap.reconstruction.as_ref().filter(|j| j.session_dir == *dir).map(|j| j.progress.clamp(0.0, 1.0)).or_else(|| snap.away(dir).map(|a| a.fraction));
        let elsewhere = snap.made_away();
        let recording = matches!(snap.capture.state, CaptureState::Recording | CaptureState::Paused) && !snap.capture.photo_3d;
        let menu = &self.stage.host.menu;
        let visited = if matches!(self.facts.sheet, Some(Sheet::Instances | Sheet::All)) {
            let world = &snap.vrchat.world;
            let here = world.in_world.then(|| world.world_id.as_deref().zip(world.instance.as_deref()).map(|(w, i)| format!("{w}:{i}"))).flatten();
            let star = |world: &str| visit_star(snap, world);
            visited_worlds(&menu.instances, now, &self.visit_pictures, here.as_deref(), &star)
        } else { Vec::new() };
        let live = !snap.capture.photo_3d;
        // What N4N0 asks, where it shows whole; elsewhere it is answered (verify4-r21 P6).
        let asked = snap.n4n0.confirmations.iter().rev().find(|c| c.is_local()).filter(|_| self.n4n0_open());
        let (talk_question, talk_question_id) = match asked {
            Some(c) => {
                let words = c.summary.trim_end_matches(orbiters_i18n::tr("(or say yes or no)")).trim();
                if panels::talk_question_fits(words) {
                    (Some(words.to_string()), c.local_question())
                } else {
                    (Some(orbiters_i18n::tr("N4N0 asks about more than fits here: read and answer it in the chat of Orbiters' window.").to_string()), None)
                }
            }
            None => (None, None),
        };
        // While a page shows its usage pill (every page since batch 1206), the service measures the graphics card too.
        if self.facts.sheet.is_some() {
            panels::footprint_sheet::watch(&*self.backend);
        }
        Facts {
            corner: panels::Corner {
                service: snap.vrchat_service.health,
                incident: snap.vrchat_service.incidents.first().cloned(),
                // The first row is Orbiters - N4N0 as a whole (controller/n4n0.rs, `footprint`): its processor share is of one
                // core, the pill says it of the whole computer (each read averages the seconds since the last one).
                // As the pill says them (whole percents, `panels::usage_words`): a reading that changes no word changes no fact, and
                // so paints nothing again.
                cpu_percent: snap.n4n0.resources.first().filter(|r| !r.part && r.memory_mb > 0.0).map(|r| as_said(r.cpu_percent / crate::perf::cores())),
                gpu_percent: snap.n4n0.resources.first().filter(|r| !r.part).and_then(|r| r.gpu_percent).map(as_said),
                quit: snap.quit_all.state,
                quit_selection: self.quit_selection,
                virtual_desktop_active: snap.virtual_desktop_active,
                quit_said: snap.quit_all.said.clone(),
                armed: self.armed.filter(|(_, at)| at.elapsed() < ARM_FOR).map(|(a, _)| a),
                record: (snap.settings.video.overlay_record_button && snap.video_recording()).then(|| panels::RecordPill {
                    recording: snap.video_rec.state != crate::state::VideoRecState::Idle,
                    seconds: snap.video_rec.seconds,
                    mic: snap.video_rec.microphone(snap.settings.video.microphone),
                }),
            },
            recording,
            rec_starting: live && snap.capture.state == CaptureState::Starting,
            rec_stopping: live && (snap.capture.state == CaptureState::Stopping || (self.stop_asked.is_some_and(|at| at.elapsed() < STOP_SAID_FOR) && snap.capture.state != CaptureState::Idle)),
            camera: self.camera_now(snap),
            // Its picture is added per part, in `paint`, as what plays's is.
            share_here: panels::share_here::tile(&snap.explorer, self.share_asking),
            recording_seconds: recording.then(|| snap.capture.stats.as_ref().map_or(0, |s| s.elapsed_s as u32)),
            capture_busy: !matches!(snap.capture.state, CaptureState::Idle),
            countdown: snap.n4n0.photo_countdown,
            picture_flying: snap.capture.photo_3d && !matches!(snap.capture.state, CaptureState::Idle),
            // Their pictures are looked up per part, in `paint`.
            // Off the gallery, the one empty gallery: galleries are compared by being the same list, and a new empty one each turn made the facts differ each turn, so that
            // every part was painted again every turn a menu was up, to change no pixel (the paint bench counted them).
            recent: if self.facts.sheet == Some(Sheet::Pictures) { self.recents.shown.clone() } else { panels::Gallery::none() },
            gallery_filter: self.facts.gallery_filter,
            gallery_reading: self.recents.rx.is_some() && self.recents.loaded.is_empty(),
            social_picking: self.facts.sheet == Some(Sheet::Pictures) && self.social_picking,
            opened: self.facts.opened,
            view_full: self.facts.view_full,
            opened_picture: None,
            opened_view: None,
            closing: panels::ClosingFacts { still: self.facts.sheet == Some(Sheet::Closing) && snap.settings.reduce_motion, ..Default::default() },
            recent_making: if self.facts.sheet == Some(Sheet::Pictures) && (snap.reconstruction.is_some() || !snap.reconstruct_queue.is_empty() || !elsewhere.is_empty()) {
                let named = snap.reconstruction.iter().map(|j| &j.session_dir).chain(snap.reconstruct_queue.iter()).chain(&elsewhere);
                let tiles = named.filter_map(|dir| self.recents.loaded.iter().find(|r| r.session && !r.has_view && r.key == *dir)?.at);
                let mut tiles: Vec<usize> = tiles.collect();
                tiles.sort_unstable();
                tiles.dedup();
                tiles.into_iter().filter_map(|n| Some((n, making_3d(&self.recents.tile(n)?.key, snap)?))).collect()
            } else {
                Vec::new()
            },
            recent_later: if self.facts.sheet == Some(Sheet::Pictures) {
                let mut later: Vec<usize> = snap.reconstruction.iter().map(|j| &j.session_dir).chain(snap.reconstruct_queue.iter()).filter(|dir| snap.made_after_vr(dir)).filter_map(|dir| self.recents.loaded.iter().find(|r| r.session && r.key == **dir)?.at).collect();
                later.sort_unstable();
                later
            } else {
                Vec::new()
            },
            recent_away: if self.facts.sheet == Some(Sheet::Pictures) {
                elsewhere.iter().filter_map(|dir| self.recents.loaded.iter().find(|r| r.session && r.key == *dir)?.at).collect()
            } else {
                Vec::new()
            },
            make_away: if self.facts.sheet == Some(Sheet::Pictures) {
                let nowhere = std::path::Path::new("");
                let making = elsewhere.first().and_then(|dir| snap.away(dir)).map(|a| a.device).filter(|id| !id.is_empty());
                making.or_else(|| snap.helpers(nowhere).into_iter().next().map(|(id, _)| id)).map(|id| (crate::made_on::key(&id), snap.computer_name(&id)))
            } else {
                None
            },
            clip: self.clip.as_ref().map(|c| c.info.clone()),
            world_video_picture: if self.facts.sheet == Some(Sheet::All) { menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url)).and_then(|id| self.stage.host.picture(&id, false)) } else { None },
            strip_caption: self.list.iter().any(|p| p.zone == Zone::QmStrip),
            // On the right hand the wing and Quit everything lie left of the menu (`vr::quick_menu_places`).
            wing_on_the_left: self.list.iter().any(|p| p.zone == Zone::QmQuit && p.placed.rect.center().x < 0.0),
            // While a colour is held on the bar, that one.
            orbit: {
                let mut orbit = if self.hue_held.is_none() {
                    self.style_seen.as_ref().map_or_else(|| crate::appearance::orbit(&snap.settings), |s| s.0)
                } else {
                    crate::appearance::orbit(&snap.settings)
                };
                if self.hue_held.is_some() {
                    (orbit.accent, orbit.retro_color, orbit.closing_color) = (self.facts.orbit.accent, self.facts.orbit.retro_color, self.facts.orbit.closing_color);
                }
                orbit
            },
            vr_output: snap.settings.vr_audio.output.as_ref().map(|e| e.name.clone()),
            calibration_check: snap.settings.calibration_check,
            splat_timings: snap.settings.splat_timings,
            language_choice: crate::language::chosen(&snap.settings),
            // Only what is on the page: they change as it is made and as time goes, and there may be tens of thousands.
            recent_words: if self.facts.sheet == Some(Sheet::Pictures) {
                let mut first = usize::MAX;
                let mut last = 0usize;
                let mut count = 0usize;
                if let Some(panel) = self.takeover.as_ref() {
                    for item in &panel.items {
                        if let panels::Look::Capture(n) | panels::Look::BigPicture(n) = item.look {
                            first = first.min(n);
                            last = last.max(n);
                            count += 1;
                        }
                    }
                }
                let lang = orbiters_i18n::language();
                let minute = now / 60;
                let shown_len = self.recents.shown.len();
                let hit = snap.reconstruction.is_none()
                    && elsewhere.is_empty()
                    && self.recent_words_cache.as_ref().is_some_and(|c| {
                        c.0 == first && c.1 == last && c.2 == count && c.3 == minute && c.4 == shown_len && c.5 == lang
                    });
                if hit {
                    self.recent_words_cache.as_ref().unwrap().6.clone()
                } else {
                    let built: std::sync::Arc<Vec<(usize, String, Option<f32>)>> = std::sync::Arc::new(
                        self.takeover
                            .iter()
                            .flat_map(|panel| &panel.items)
                            .filter_map(|i| if let panels::Look::Capture(n) | panels::Look::BigPicture(n) = i.look { Some(n) } else { None })
                            .filter_map(|n| self.recents.tile(n).map(|r| (n, recent_state(r, snap, now), progress(&r.key))))
                            .collect(),
                    );
                    if snap.reconstruction.is_none() && elsewhere.is_empty() {
                        self.recent_words_cache = Some((first, last, count, minute, shown_len, lang, built.clone()));
                    } else {
                        self.recent_words_cache = None;
                    }
                    built
                }
            } else {
                static EMPTY: std::sync::OnceLock<std::sync::Arc<Vec<(usize, String, Option<f32>)>>> = std::sync::OnceLock::new();
                EMPTY.get_or_init(|| std::sync::Arc::new(Vec::new())).clone()
            },
            recent_pictures: Vec::new(),
            gallery_set: self.facts.gallery_set.clone(),
            view_said: self.facts.view_said.clone(),
            view_small: self.facts.view_small,
            sheet_hole: self.facts.sheet_hole,
            hint_band: self.list.iter().any(|p| p.zone == Zone::SheetHint),
            camera_words_here: self.list.iter().any(|p| p.zone == Zone::CameraCaption && p.shown),
            hero_captures: Vec::new(),
            hero_capture_names: Vec::new(),
            hero_picture: None,
            reconstructing: snap.reconstruction.as_ref().map(|j| j.progress.clamp(0.0, 1.0)).or_else(|| elsewhere.first().and_then(|dir| snap.away(dir)).map(|a| a.fraction)),
            waiting: snap.reconstruct_queue.len(),
            desktop: snap.n4n0.desktop_mode || !snap.steamvr.running,
            // What the tile shows is what its press flips (the menu's switch, the setting with a press not yet saved): one value
            // (batch 1203: the tile was lit from the setting while its press flipped the menu's own copy).
            fast_walk: menu.fast_walk,
            fast_walk_lesser: snap.steamvr.walk_path.and_then(crate::state::WalkPath::lesser_short),
            n4n0: snap.settings.n4n0.enabled,
            assistant_off: !self.assistant_now(snap),
            music: menu.media.as_ref().map(|m| (m.title.clone(), m.playing)),
            music_by: menu.media.as_ref().map_or(String::new(), |m| m.artist.clone()),
            art: None,
            no_kit: snap.worn_kit == Some(false),
            // The menu's copy: a press shows at once, the setting following (`MenuHost`'s echoes).
            timer: menu.photo_timer,
            // The length just chosen here, until the settings say it back.
            length: self.length_held.filter(|(_, at)| at.elapsed() < LENGTH_HELD_FOR).map_or(snap.settings.photo_3d, |(length, _)| length),
            can_call: menu.calls_ready,
            calls_soon: menu.calls_soon,
            mics: self.facts.mics.clone(),
            mics_read: self.facts.mics_read,
            mic_use: self.facts.mic_use,
            voice_on: self.facts.voice_on,
            voice_mic: self.facts.voice_mic.clone(),
            n4n0_mic: self.facts.n4n0_mic.clone(),
            // Always offered (batch 1216 [29]): its switch works whatever VRChat wears, and its page says when the avatar
            // is not known yet. Hidden until then, the owner could not find it.
            can_states: true,
            states_locomotion: (snap.n4n0.states.locomotion.is_some() || snap.n4n0.states.avatar_id.is_some()).then(|| {
                crate::states_view::states_line(&snap.n4n0.states)
            }),
            keep_pose: self.keep_pose_now(snap),
            video_cacher: snap.video_cacher,
            deleting_state: self.deleting_state.as_ref()
                .filter(|(avatar, _, at)| at.elapsed() < ARM_FOR && snap.n4n0.states.avatar_id.as_ref() == Some(avatar))
                .map(|(_, id, _)| id.clone()),
            can_copy_playing: !layout::target_state(menu, Target::CopyPlaying).hidden,
            // Where a card can be dropped at all: Drop link then does it in one press, copied or not.
            can_drop_playing: menu.can_drop,
            drop_why: panels::DropWhy::of_status(menu.can_drop, &snap.n4n0),
            player_why: crate::hand_player::PlayerWhy::of_snapshot(snap),
            playing_link_copied: menu.media.as_ref().and_then(|m| m.video.as_deref()).is_some_and(|v| menu.copied.as_deref() == Some(v)),
            can_light: menu.light.is_some(),
            vr_close: self.sharp > 1.0,
            mac: self.mac,
            mac_camera: self.mac && snap.launcher.camera,
            picture_mode: self.facts.picture_mode,
            bloomed: self.facts.bloomed,
            hint: self.facts.hint,
            view_showing: self.facts.view_showing,
            view_dir: self.facts.view_dir.clone(),
            gallery_pointed: self.facts.gallery_pointed,
            // Busy until the answer comes, however long it takes; what it said a while after (batch 1201 A).
            invite_chip: self.invited.as_ref().filter(|_| menu.invite_waiting || menu.invite_answered_at.is_some_and(|at| at.elapsed() < INVITE_SAID_FOR)).map(|(place, _)| {
                let state = if menu.invite_waiting {
                    panels::InviteChip::Asking
                } else {
                    match menu.invite_went {
                        Some(true) => panels::InviteChip::Sent,
                        Some(false) => panels::InviteChip::Failed,
                        None => panels::InviteChip::Asking,
                    }
                };
                (place.clone(), state)
            }),
            invite_vrchat: menu.invite_vrchat.is_some() && !menu.invite_waiting,
            video_copied: self.copied.filter(|(_, at)| at.elapsed() < Duration::from_secs(2)).map(|(i, _)| i),
            videos: if self.facts.sheet == Some(Sheet::Results) {
                menu.results
                    .iter()
                    .map(|v| panels::VideoTile { id: v.id.clone(), title: v.title.clone(), channel: v.channel.clone(), duration: v.duration.clone(), picture: self.stage.host.picture(&v.id, false) })
                    .collect()
            } else {
                Vec::new()
            },
            videos_for: menu.results_for.clone(),
            history: if self.facts.sheet == Some(Sheet::VideoHistory) {
                let copied = self.history_copied.filter(|(_, at)| at.elapsed() < Duration::from_secs(2)).map(|(i, _)| i);
                self.history.facts(self.facts.gallery_scroll, copied, snap.vrchat.log_found, now, |id| self.stage.host.picture(id, false))
            } else if self.facts.sheet == Some(Sheet::Menu) && panels::history_sheet::show_recent(&self.stage.host.menu) {
                let copied = self.history_copied.filter(|(_, at)| at.elapsed() < Duration::from_secs(2)).map(|(i, _)| i);
                self.history.recent_facts(panels::history_sheet::RECENT_MAX, copied, snap.vrchat.log_found, now, |id| self.stage.host.picture(id, false))
            } else {
                Default::default()
            },
            // Switched off by the person: what Ask N4N0 shows is how to turn it on again, whatever else would stop it.
            talk: if self.assistant_now(snap) { talk_now(snap) } else { panels::TalkNow::AssistantOff },
            talk_auto: snap.n4n0.voice.automatic,
            talk_heard: snap.n4n0.voice.provisional.as_ref().filter(|_| self.n4n0_open()).map(|p| p.text.clone()),
            talk_signing_in: snap.account.state == crate::state::AccountState::SigningIn,
            tracking: snap.n4n0.tracking.as_ref().map(|t| (snap.settings.tracking.enabled, snap.settings.tracking.ms, t.note.clone())),
            space: if self.facts.sheet == Some(Sheet::Tracking) { panels::SpaceFacts::of(snap, self.space_page) } else { Default::default() },
            tracking_note: snap.n4n0.tracking_note.clone(),
            smoothing_held: self.smoothing_held,
            social: if self.facts.sheet != Some(Sheet::Social) {
                panels::social_sheet::preview(snap, &self.social, orbiters_core::launcher_seen::now())
            } else {
                let mut s = panels::social_sheet::facts(snap, &self.social, orbiters_core::launcher_seen::now(), self.facts.desktop, self.stage.host.menu.layout, self.assistant_now(snap), self.social_list_at());
                if !snap.settings.reduce_motion
                    && (s.play_intent.as_ref().is_some_and(|p| p.brightness > 0.0) || !s.play_grid.is_empty())
                {
                    s.play_phase = ((orbiters_n4n0::unix_ms() / 125) % (crate::play_intent_ui::OVERLAY_PHASE_STEPS as u64)) as u8;
                }
                // A question that is not read whole over the keys takes their place until it is answered (what is typed stays).
                if s.keys && talk_question.as_deref().is_some_and(|q| !panels::talk_question_fits_over_keys(q)) {
                    s.keys = false;
                }
                s
            },
            avatar_gun: if self.facts.sheet == Some(Sheet::AvatarGun) { panels::avatar_gun_sheet::facts(&self.gun_store, snap, self.gun_picked.as_ref().map(|(id, _)| id.as_str())) } else { Default::default() },
            can_avatar_gun: snap.avatar_gun.gun,
            public_avatars: if self.facts.sheet == Some(Sheet::PublicAvatars) {
                let mut facts = panels::public_avatars_sheet::facts_for(&self.avatars, snap, self.avatars_typing, self.facts.desktop, self.avatars_cursor, self.stage.host.menu.layout);
                facts.favorite_page = self.avatar_favorite_page.as_ref().map(|(_, page)| *page);
                facts
            } else { Default::default() },
            status: if self.facts.sheet == Some(Sheet::ServiceStatus) { snap.vrchat_service.clone() } else { Default::default() },
            footprint: if self.facts.sheet == Some(Sheet::Footprint) {
                // While the page shows, the service measures the graphics card (asked at most every two seconds).
                self.footprint_minutes.follow(snap);
                panels::footprint_sheet::watch(&*self.backend);
                if self.footprint_minutes.lacks() {
                    panels::footprint_sheet::fill(&*self.backend);
                }
                panels::footprint_sheet::FootprintFacts::of(snap, self.footprint_view, self.footprint_minutes.shown())
            } else {
                Default::default()
            },
            booster: if self.facts.sheet == Some(Sheet::Booster) { panels::BoosterFacts::of(snap, self.booster_details, self.booster_asking, self.booster_held) } else { Default::default() },
            problem: if self.facts.sheet == Some(Sheet::Problem) { self.problem_facts(snap) } else { Default::default() },
            free_space: if self.facts.sheet == Some(Sheet::FreeSpace) {
                let now_day_secs = (time::OffsetDateTime::now_utc().unix_timestamp() / 86_400) * 86_400;
                let choice = self.free_space_choice_now(snap);
                let move_choice = self.free_space_move_choice.filter(|i| *i < snap.settings.picture_folders.len())
                    .or_else(|| (!snap.settings.picture_folders.is_empty()).then_some(0));
                panels::FreeSpaceFacts {
                    tab: self.free_space_tab,
                    status: snap.quick_clean.clone(),
                    choice,
                    captures_open: self.free_space_captures_open,
                    now_day_secs,
                    picture_move: snap.picture_move.clone(),
                    picture_folders: snap.settings.picture_folders.clone(),
                    // What the service's look found when Move opened (review C9: no reading of the disk here, on every turn).
                    move_source: snap.picture_move.source.clone(),
                    move_ready: snap.picture_move.ready,
                    move_choice,
                    move_unfinished: snap.picture_move.unfinished,
                }
            } else {
                Default::default()
            },
            free_space_bytes: self.free_space_bytes,
            translate: panels::TranslateFacts {
                // On the desktop it is on once turned on there (verify2-r15 S3).
                enabled: snap.settings.translate.enabled && (!self.facts.desktop || snap.settings.translate.window_on),
                provider: snap.settings.translate.provider,
                target: crate::overlay::translate::target(&snap.settings),
                keep_english: snap.settings.translate.keep_english,
                // The desktop reads VRChat's window: its own agreement (verify-r15 B7).
                agreed: if self.facts.desktop { snap.settings.translate.orbiters_agreed_window } else { snap.settings.translate.orbiters_agreed },
                show: snap.settings.translate.show,
                camera: snap.settings.translate.camera,
                status: (*snap.translate).clone(),
                // While the page shows, its processes are measured every second for the model's memory line (batch 1203).
                usage: if self.facts.sheet == Some(Sheet::Translate) {
                    panels::watch_translation(&*self.backend);
                    (*snap.n4n0.resources).clone()
                } else {
                    Vec::new()
                },
            },
            talk_lines: if self.n4n0_open() {
                snap.n4n0.lines.iter().map(|l| (l.who == orbiters_n4n0::status::N4n0Who::You, l.text.clone())).collect()
            } else {
                Vec::new()
            },
            // What the answers name, under them as cards (batch 1129 I), with what their buttons go by.
            talk_refs: if self.n4n0_open() { snap.n4n0.lines.iter().map(|l| if l.streaming { Vec::new() } else { l.refs.clone() }).collect() } else { Vec::new() },
            talk_account: match &snap.launcher.source {
                orbiters_core::launcher::Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id.clone()),
                _ => None,
            },
            talk_worlds: self.worlds_here,
            // What N4N0 asks, does and did (REQUEST20 6), on its page.
            talk_question,
            // Its number goes with the Yes or No pressed on it: a late press answers nothing newer (verify-r21 1).
            talk_question_id,
            talk_epoch: snap.n4n0.account_epoch,
            talk_press: snap.n4n0.voice.press,
            talk_conversation: snap.n4n0.conversation,
            talk_retry: snap.n4n0.assistant.failure.as_ref().filter(|f| f.retry && !snap.n4n0.thinking && self.n4n0_open()).map(|f| {
                let now = orbiters_n4n0::unix_ms();
                (f.id, f.label(now), f.waits(now) == 0)
            }),
            talk_doing: snap.n4n0.assistant.doing.clone().filter(|_| self.n4n0_open()),
            sayable: if self.n4n0_open() && snap.n4n0.lines.is_empty() {
                panels::say::now(&panels::say::Now::of(snap, menu.media.as_ref().map(|m| m.playing), !menu.instances.is_empty()))
            } else {
                Vec::new()
            },
            talk_mic: snap.n4n0.voice.silent.clone().or_else(|| snap.n4n0.voice.mic.clone()).unwrap_or_default(),
            talk_hears: self.talk_hears.clone(),
            talk_log: if self.n4n0_open() { talk_log_rows(&snap.n4n0.assistant.log, orbiters_n4n0::unix_ms()) } else { Vec::new() },
            talk_actions: self.facts.talk_actions,
            // On its own page it is all there already.
            n4n0_says: snap.n4n0.panel.clone().filter(|_| !self.n4n0_open()),
            wake_word: snap.settings.n4n0.wake_words.first().filter(|_| snap.settings.n4n0.wake_word).cloned(),
            gallery_scroll: self.facts.gallery_scroll,
            gallery_layout: snap.settings.photos_layout,
            // The playing app's own volume where Windows has one for it, the computer's where apps have none (Enzo, 2026-11-16).
            // Held, where it is held (a reading of the mixer in between never pulls it back).
            volume: match menu.playing_volume() {
                Some(PlayingVolume::App(v) | PlayingVolume::Computer(v)) => Some(self.volume_held.map_or((v.percent, v.muted), |held| (held, false))),
                Some(PlayingVolume::NotFound) | None => None,
            },
            volume_unfound: menu.playing_volume() == Some(PlayingVolume::NotFound),
            music_app: match (&menu.media, menu.playing_volume()) {
                (Some(m), Some(PlayingVolume::App(_))) => m.app.clone(),
                _ => String::new(),
            },
            music_times: menu.media.as_ref().and_then(|m| {
                let of = m.duration?;
                // Under the pointer it is where the pointer is; just moved, where it was moved to until the app says so too.
                let at = self
                    .seeking
                    .map(|f| (f * of as f32) as u32)
                    .or(self.seek_asked.filter(|(_, at)| at.elapsed() < MEDIA_CATCHES_UP).map(|(s, _)| s))
                    .or(m.position)?;
                Some((at, of))
            }),
            can_seek: menu.media.as_ref().is_some_and(|m| m.can_seek),
            world_video: menu.world_video.as_ref().map(|v| v.title.as_deref().map_or_else(|| v.url.clone(), panels::clean_title)),
            key_caps: self.key_caps,
            hidden: self.hidden,
            peek: self.peek,
            digits: self.open == Some(Around::Wheel) && self.takeover.is_none() && (snap.n4n0.desktop_mode || !snap.steamvr.running),
            beside_wing: self.open == Some(Around::QuickMenu) && self.list.iter().any(|p| Zone::WING.contains(&p.zone) || p.zone == Zone::QmStrip),
            favorite_choosing: self.favorite_choice.as_ref().and_then(|id| visited.iter().position(|v| v.world_id == *id && matches!(v.star, panels::VisitStar::On(_) | panels::VisitStar::Off))),
            favorite_lists: if self.favorite_choice.is_some() {
                snap.world_favorites.groups.iter().map(|(tag, name)| panels::FavoriteList { name: if name.trim().is_empty() { tag.clone() } else { name.clone() }, held: snap.world_favorites.held(tag) }).collect()
            } else {
                Vec::new()
            },
            worlds_visited: visited,
            // The invite's whole answer while it is the latest (batch 1201 A: what to do was cut off), else the menu's notice.
            invite_said: {
                let answer = menu.invite_said.clone().filter(|_| !menu.invite_waiting && self.invited.is_some() && menu.invite_answered_at.is_some_and(|at| at.elapsed() < INVITE_SAID_FOR));
                match self.facts.sheet {
                    Some(Sheet::Instances | Sheet::Results | Sheet::VideoHistory) => answer.or_else(|| menu.notice.as_deref().map(|said| tr(said).to_string())),
                    // The answers' cards' Invite me (N4N0's conversation in Social): its answer only.
                    Some(Sheet::Social) => answer,
                    _ => None,
                }
            },
            note: self.facts.note.clone(),
            picture_wait: snap.n4n0.photo_wait,
            pointed: self.facts.pointed,
            sheet: self.facts.sheet,
            sheet_title: self.facts.sheet_title.clone(),
            tab_slide: self.facts.tab_slide,
        }
    }

    /// Takes the menu's own business for a turn while it is on the sheet: what it fetches, what comes back, and telling the service: only its keyboard needs it to know (keys go to the
    /// keyboard page). Opening a page does not start N4N0 listening: that is what Ask N4N0 is for.
    pub fn menu_turn(&mut self, snap: &Snapshot) {
        use orbiters_n4n0::Clipboard as _;
        use orbiters_n4n0_core::menu::KeyInput;
        self.follow_mics(snap, 0.011);
        let on_sheet = self.facts.sheet == Some(Sheet::Menu);
        self.report_menu();
        if let Some(worlds) = self.stage.worlds.as_mut().filter(|w| w.open) {
            worlds.keys(&snap.n4n0.keys);
        }
        self.avatars_turn(snap);
        self.problem_turn(snap);
        let desktop = self.facts.desktop;
        let mut left_menu_field = false;
        let menu_focused = on_sheet && (!desktop || self.menu_typing);
        let host = &mut self.stage.host;
        let mut effects = if menu_focused {
            let on_search = host.menu.page == Page::Search;
            host.take_keys_with(
                &snap.n4n0,
                || crate::device::WindowsClipboard.paste(),
                |s| {
                    let _ = crate::device::WindowsClipboard.copy(s);
                },
                |key| {
                    if desktop && on_search && *key == KeyInput::Escape {
                        left_menu_field = true;
                        true
                    } else {
                        false
                    }
                },
            )
        } else {
            // Keep key sequence watermark up to date even while unfocused.
            let _ = host.take_keys_with(&snap.n4n0, || None, |_| {}, |_| true);
            Vec::new()
        };
        effects.extend(host.poll());
        if host.effects(effects, snap, &self.backend) && on_sheet {
            self.close_sheet();
        }
        if left_menu_field {
            self.menu_typing = false;
            self.dirty_takeover();
        }
        self.serve_social(snap);
        self.report_menu();
    }

    /// Physical keyboard input for Public Avatars' search field.
    pub(super) fn avatars_turn(&mut self, snap: &Snapshot) {
        use orbiters_n4n0::Clipboard as _;
        use orbiters_n4n0_core::menu::KeyAction;
        let newest = snap.n4n0.keys.last().map_or(0, |(n, _)| *n);
        let seen = self.avatars_keys_seen.replace(newest);
        if self.facts.sheet != Some(Sheet::PublicAvatars) || !self.avatars_typing {
            return;
        }
        let Some(seen) = seen else { return };
        let mut query = self.avatars.query().to_string();
        let mut changed = false;
        let mut submitted = false;
        let mut left = false;
        for (n, key) in &snap.n4n0.keys {
            if n.wrapping_sub(seen) as i32 <= 0 {
                continue;
            }
            let action = self.avatars_cursor.apply(
                &mut query,
                orbiters_core::avatar_search::QUERY_MAX,
                true,
                key,
                || crate::device::WindowsClipboard.paste(),
                |s| {
                    let _ = crate::device::WindowsClipboard.copy(s);
                },
            );
            match action {
                KeyAction::Edited => changed = true,
                KeyAction::Ignored => {}
                KeyAction::Submit => submitted = true,
                KeyAction::Leave => left = true,
            }
        }
        if changed {
            self.avatars.set_query(&query);
            self.avatars_to_top();
            self.dirty_takeover();
        }
        if submitted {
            self.avatars.search_now();
            if !self.facts.desktop {
                self.avatars_typing = false;
            }
            self.avatars_to_top();
            self.dirty_takeover();
        }
        if left {
            self.avatars_typing = false;
            self.dirty_takeover();
        }
    }

    /// Social (batch 1201 D): the conversation `key` opened (the list's page stays; their instances asked again if shown).
    pub(super) fn social_pick(&mut self, key: panels::SocialKey, snap: &Snapshot) {
        if self.social.open != key {
            self.social.instances = false;
            self.social.heatmap_expanded = false;
            self.social.heatmap_hover = None;
        }
        if std::mem::take(&mut self.social.finding) && self.social.typing {
            self.social.typing = false;
            self.report_menu();
        }
        let on_page = self.facts.sheet == Some(Sheet::Social);
        if self.social.open == panels::SocialKey::N4n0 && key != panels::SocialKey::N4n0 && self.ask_open {
            self.stop_talking();
        }
        self.social.open = key;
        if on_page && key == panels::SocialKey::N4n0 && !self.ask_open {
            // Hands-free when the person asked to talk to N4N0 (N4N0 chosen among the conversations, its Talk).
            let quiet = !std::mem::take(&mut self.ask_asked);
            self.backend.n4n0(N4n0Command::AskPage { open: true, quiet });
            self.ask_open = true;
        }
        // Someone met who is no friend: nothing to send them, their instances at once.
        if let Some(id) = self.social_person(snap) {
            if !snap.launcher.friends.iter().any(|f| f.id == id) {
                self.social.instances = true;
                self.backend.social(crate::controller::social::Command::ClosePresence {
                    surface: crate::ipc::PresenceSurface::Overlay,
                });
                self.backend.social(crate::controller::social::Command::History { person: id });
            } else {
                // Request presence heatmap off the UI thread so the compressed strip under the head fills in immediately.
                let period = self.social.heatmap_period;
                if snap
                    .social
                    .heatmap(crate::ipc::PresenceSurface::Overlay)
                    .is_none_or(|h| h.person != id || h.period != period)
                {
                    self.backend.social(crate::controller::social::Command::Presence {
                        surface: crate::ipc::PresenceSurface::Overlay,
                        person: id,
                        period,
                    });
                }
            }
        } else {
            self.backend.social(crate::controller::social::Command::ClosePresence {
                surface: crate::ipc::PresenceSurface::Overlay,
            });
        }
        self.social_to_end = true;
        self.social.dictating = None;
        (self.social.selected, self.social.report) = (None, None);
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
        }
    }

    /// Social's field sent (batch 1202): to N4N0, or with an invite or an invite request to the open friend. What was typed stays until
    /// VRChat took it ([`Self::serve_social`]), so that nothing typed is lost to a refusal.
    pub(super) fn social_send_draft(&mut self, snap: &Snapshot) {
        let text = self.social.draft.trim().to_string();
        let picture = self.social.attached.as_ref().map(|(path, _)| path.clone()).filter(|_| matches!(self.social.open, panels::SocialKey::Person(_)));
        if text.is_empty() && picture.is_none() {
            return;
        }
        match self.social.open {
            panels::SocialKey::N4n0 => {
                let text: String = text.chars().take(panels::social_sheet::ASK_MOST).collect();
                self.backend.n4n0(N4n0Command::Ask { text, stamp: None });
                self.social.draft.clear();
            }
            panels::SocialKey::Person(_) => {
                let Some(to) = self.social_person(snap) else { return };
                // An Orbiters message (batch 1204) when they can get one and it goes with no invite and no picture.
                if picture.is_none() && !self.social.with_invite && panels::social_sheet::orbiters_to(snap, &to) {
                    let text: String = text.chars().take(crate::parts::social::ORBITERS_TEXT_MAX).collect();
                    self.backend.social(crate::controller::social::Command::Message { to, text, op: crate::controller::social_seal::new_op(), epoch: snap.n4n0.account_epoch });
                    self.social.draft.clear();
                    self.social.typing &= self.facts.desktop;
                    self.social_to_end = true;
                    self.report_menu();
                    self.dirty_takeover();
                    return;
                }
                let text: String = text.chars().take(panels::social_sheet::MESSAGE_MOST).collect();
                // A picture joined goes with it (VRChat Plus): made ready and sent on this press only, as the window's composer does.
                let action = if let Some(picture) = picture {
                    orbiters_core::launcher::Action::InviteWithPicture { to: to.clone(), invite: self.social.with_invite, message: (!text.is_empty()).then_some(text), picture }
                } else if self.social.with_invite {
                    orbiters_core::launcher::Action::Invite { to: to.clone(), message: Some(text) }
                } else {
                    orbiters_core::launcher::Action::RequestInviteSaying { to: to.clone(), message: text }
                };
                self.social_send(snap, to, action);
            }
            panels::SocialKey::Room => return,
        }
        // In a headset the keys go, to show the conversation; the computer's keyboard stays on.
        self.social.typing &= self.facts.desktop;
        self.social_to_end = true;
        self.report_menu();
        self.dirty_takeover();
    }

    /// Social's turn (batch 1202): the scope faces are read with, faces that came in, the computer's keys and N4N0's dictation for the
    /// field, the conversation kept at its newest as lines come, the field let go when the page is.
    pub(super) fn social_turn(&mut self, snap: &Snapshot) {
        let scope = crate::controller::vrchat_data::Scope::of(snap);
        if self.face_scope.as_ref() != Some(&scope) {
            self.face_scope = Some(scope);
            self.faces_gen = self.faces_gen.wrapping_add(1).max(1);
        }
        if self.faces.as_mut().is_some_and(|f| f.arrived()) {
            self.faces_gen = self.faces_gen.wrapping_add(1).max(1);
            let sheet = matches!(self.facts.sheet, Some(Sheet::Social | Sheet::All));
            for panel in self.list.iter_mut().filter(|p| p.zone == Zone::WingSocial) {
                panel.dirty = true;
            }
            if sheet {
                self.dirty_takeover();
            }
        }
        let on_page = self.facts.sheet == Some(Sheet::Social) && self.open.is_some();
        if !on_page && (self.social.typing || self.social.dictating.is_some()) {
            self.social.typing = false;
            self.social.dictating = None;
            self.report_menu();
        }
        if self.facts.sheet != Some(Sheet::Pictures) {
            self.social_picking = false;
        }
        // "Only friends with N4N0" as pressed, until the settings say it back.
        if self.social.with_n4n0 == Some(snap.settings.orbit.friends_with_n4n0) {
            self.social.with_n4n0 = None;
        }
        if !on_page {
            return;
        }
        // Whether Orbiters takes reports from this member (Report… only then), asked at most once a minute while Social shows.
        if self.reports_asked.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.reports_asked = Some(Instant::now());
            self.backend.social(crate::controller::social::Command::ReportsOpen { epoch: snap.n4n0.account_epoch });
        }
        // The computer's keys, while the field takes them.
        let newest = snap.n4n0.keys.last().map_or(0, |(n, _)| *n);
        let seen = self.social_keys_seen.replace(newest);
        if let (true, Some(seen)) = (self.social.typing, seen) {
            use orbiters_n4n0::Clipboard as _;
            use orbiters_n4n0_core::menu::KeyAction;
            let finding = self.social.finding;
            let most = if finding { panels::social_sheet::MESSAGE_MOST } else { panels::social_sheet::most_typed(&self.facts.social) };
            let (mut send, mut found) = (false, false);
            for (n, key) in &snap.n4n0.keys {
                if n.wrapping_sub(seen) as i32 <= 0 {
                    continue;
                }
                let (into, cursor) = if finding { (&mut self.social.search, &mut self.social.search_cursor) } else { (&mut self.social.draft, &mut self.social.draft_cursor) };
                let action = cursor.apply(
                    into,
                    most,
                    false,
                    key,
                    || crate::device::WindowsClipboard.paste(),
                    |s| {
                        let _ = crate::device::WindowsClipboard.copy(s);
                    },
                );
                match action {
                    KeyAction::Edited => {
                        if finding {
                            self.social_list_to_top();
                        }
                        self.dirty_takeover();
                    }
                    KeyAction::Ignored => {}
                    KeyAction::Submit if finding => found = true,
                    KeyAction::Submit => send = true,
                    KeyAction::Leave => {
                        self.social.typing = false;
                        self.social.finding = false;
                        self.report_menu();
                        self.dirty_takeover();
                    }
                }
            }
            if send {
                self.social_send_draft(snap);
            }
            // Enter in the search: the first friend it finds, opened (the keys let go).
            if found {
                match Some(&self.social.search).filter(|s| !s.trim().is_empty()).and_then(|s| panels::social_sheet::first_found(snap, s)) {
                    Some(key) => self.social_pick(key, snap),
                    None => {
                        self.social.typing = false;
                        self.report_menu();
                    }
                }
            }
        }
        // What N4N0 heard for the field.
        if let Some(since) = self.social.dictating {
            match &snap.n4n0.dictation {
                Some((n, text)) if self.social_dictation_seen.is_some_and(|seen| seen != *n) => {
                    self.social_dictation_seen = Some(*n);
                    let most = panels::social_sheet::most_typed(&self.facts.social);
                    let joined = if self.social.draft.trim().is_empty() { text.trim().to_string() } else { format!("{} {}", self.social.draft.trim_end(), text.trim()) };
                    self.social.draft = joined.chars().take(most).collect();
                    self.social.dictating = None;
                    self.report_menu();
                    self.dirty_takeover();
                }
                _ if since.elapsed() > Duration::from_secs(20) => {
                    self.social.dictating = None;
                    self.report_menu();
                    self.dirty_takeover();
                }
                _ => {}
            }
        }
        // The conversation from its newest when opened, and kept there as lines come (unless scrolled up to read).
        let activity = panels::social_sheet::has_heatmap(&self.facts.social) && self.facts.social.heatmap_expanded;
        if self.facts.social.scroll_on == panels::social_sheet::SocialList::Talk {
            let max = panels::social_sheet::talk_max(&self.facts);
            if activity {
                std::mem::take(&mut self.social_to_end);
            } else if std::mem::take(&mut self.social_to_end) || (max != self.social_talk_max && self.facts.gallery_scroll >= self.social_talk_max - 2.0) {
                (self.facts.gallery_scroll, self.gallery_to, self.throw) = (max, max, 0.0);
                self.dirty_takeover();
            }
            self.social_talk_max = max;
        } else if std::mem::take(&mut self.social_to_end) {
            self.social.talk_from_end = 0.0;
        }
    }

    /// How far Social's people's list is scrolled: the sheet's scroll while the list has it, else its own place.
    pub(super) fn social_list_at(&self) -> f32 {
        if self.facts.sheet == Some(Sheet::Social) && self.social.scroll_on == panels::social_sheet::SocialList::People {
            self.facts.gallery_scroll
        } else {
            self.social.list_scroll
        }
    }

    /// The people's list back at its top, its search changed: what it finds shows from the first.
    pub(super) fn social_list_to_top(&mut self) {
        if self.facts.sheet == Some(Sheet::Social) && self.social.scroll_on == panels::social_sheet::SocialList::People {
            (self.facts.gallery_scroll, self.gallery_to, self.throw) = (0.0, 0.0, 0.0);
        }
        self.social.list_scroll = 0.0;
    }

    /// Social's two lists share the sheet's one scroll: the list under the pointer takes it, at rest, and the other keeps its place.
    pub(super) fn social_follow_pointer(&mut self) {
        use panels::social_sheet::{heatmap_cell_at, list_at, list_max, talk_max, SocialList};
        let on_social = self.facts.sheet == Some(Sheet::Social);
        let hover = self.sheet_pointer.filter(|_| on_social).and_then(|p| heatmap_cell_at(&self.facts, p));
        if hover != self.social.heatmap_hover {
            self.social.heatmap_hover = hover;
            self.facts.social.heatmap_hover = hover;
            self.dirty_takeover();
        }
        let Some(p) = self.sheet_pointer.filter(|_| on_social) else { return };
        let to = list_at(p);
        if to == self.social.scroll_on || self.drag.is_some() || self.throw != 0.0 || (self.gallery_to - self.facts.gallery_scroll).abs() > 0.5 {
            return;
        }
        let (f, all) = (&self.facts.social, &self.facts);
        let now = self.facts.gallery_scroll;
        let next = match to {
            SocialList::Talk => {
                self.social.list_scroll = now.clamp(0.0, list_max(f));
                (talk_max(all) - self.social.talk_from_end).clamp(0.0, talk_max(all))
            }
            SocialList::People => {
                self.social.talk_from_end = (talk_max(all) - now).max(0.0);
                self.social.list_scroll.clamp(0.0, list_max(f))
            }
        };
        self.social.scroll_on = to;
        self.facts.social.scroll_on = to;
        self.facts.social.list_scroll = self.social.list_scroll;
        self.facts.social.talk_from_end = self.social.talk_from_end;
        (self.facts.gallery_scroll, self.gallery_to) = (next, next);
        self.social_talk_max = talk_max(&self.facts);
        self.dirty_takeover();
    }

    /// The standalone menu's first page (batch 1202 round 3): All tools, unless a page is up already.
    pub fn open_all_tools(&mut self, snap: &Snapshot) {
        if self.facts.sheet.is_none() {
            self.open_sheet(Sheet::All, mark("All tools"), snap);
        }
    }

    /// N4N0's conversation shows in Social: the old Ask page, merged into it (batch 1202).
    pub(super) fn n4n0_open(&self) -> bool {
        self.facts.sheet == Some(Sheet::Social) && self.social.open == panels::SocialKey::N4n0
    }

    /// The VRChat id of the person whose conversation is open.
    pub(super) fn social_person(&self, snap: &Snapshot) -> Option<String> {
        match self.social.open {
            panels::SocialKey::Person(key) => self.social.listing.person(snap, key),
            _ => None,
        }
    }

    /// The active picture-sending rule for the open Social conversation (shared by picker and send).
    pub(super) fn social_pick_rule(&self, snap: &Snapshot) -> crate::controller::invite_picture::PickRule {
        use crate::controller::invite_picture::{PickRule, SendKind};
        let friend_has_orbiters = self.social_person(snap).is_some_and(|id| panels::social_sheet::orbiters_to(snap, &id));
        let send = if friend_has_orbiters && !self.social.with_invite {
            SendKind::OrbitersMessage
        } else if self.social.with_invite {
            SendKind::Invite
        } else {
            SendKind::Request
        };
        let vrchat_plus = snap.launcher.me.as_ref().is_some_and(|me| me.look.supporter);
        PickRule { send, vrchat_plus, friend_has_orbiters }
    }

    /// Sends a boop, an invite or a request through the friends list's own sends, bound to the VRChat account signed in.
    pub(super) fn social_send(&mut self, snap: &Snapshot, to: String, action: orbiters_core::launcher::Action) {
        let orbiters_core::launcher::Source::SignedIn { user_id, .. } = &snap.launcher.source else { return };
        let before = snap.launcher.notice.clone();
        if self.backend.launcher(orbiters_core::launcher::Action::As { account: user_id.clone(), action: Box::new(action) }) {
            self.social.sending = Some((to, Instant::now(), orbiters_core::launcher_seen::now(), before));
            self.social.said = None;
        }
    }

    /// What Social's keyboard page gave (to N4N0, or a message to the open friend), and a send under way followed to its end:
    /// the conversation got it (VRChat took it), the list's notice says it failed, or no word after 25 s.
    pub(super) fn serve_social(&mut self, snap: &Snapshot) {
        use orbiters_n4n0_core::menu::Typing;
        if let Some((typing, text)) = self.stage.host.menu.take_message() {
            match typing {
                Typing::Ask => {
                    self.backend.n4n0(N4n0Command::Ask { text, stamp: None });
                    self.social.open = panels::SocialKey::N4n0;
                }
                _ => {
                    if let Some(to) = self.social_person(snap).filter(|to| !self.social.with_invite && panels::social_sheet::orbiters_to(snap, to)) {
                        let text: String = text.chars().take(crate::parts::social::ORBITERS_TEXT_MAX).collect();
                        self.backend.social(crate::controller::social::Command::Message { to, text, op: crate::controller::social_seal::new_op(), epoch: snap.n4n0.account_epoch });
                    } else if let Some(to) = self.social_person(snap) {
                        let action = if self.social.with_invite {
                            orbiters_core::launcher::Action::Invite { to: to.clone(), message: Some(text) }
                        } else {
                            orbiters_core::launcher::Action::RequestInviteSaying { to: to.clone(), message: text }
                        };
                        self.social_send(snap, to, action);
                    }
                }
            }
            if self.open.is_some() && self.takeover_place.is_some() {
                self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
            }
        }
        let Some((to, since, at, before)) = self.social.sending.clone() else { return };
        let took = snap.social.threads.get(&to).is_some_and(|t| t.iter().any(|e| e.way == orbiters_core::social::Way::Out && e.at >= at - 2));
        let notice = snap.launcher.notice.clone();
        let failed = match (&notice, notice != before) {
            (Some(orbiters_core::launcher::Notice::Failed { to: who, text, .. }), true) if *who == to => Some(text.clone()),
            (Some(orbiters_core::launcher::Notice::CoolingDown { to: who, .. }), true) if *who == to => Some(tr("You asked a moment ago: VRChat lets you ask again in a little while.").to_string()),
            (Some(orbiters_core::launcher::Notice::Error(text)), true) => Some(text.clone()),
            _ => None,
        };
        let outcome = if took {
            Some((true, tr("Sent").to_string()))
        } else if let Some(text) = failed {
            Some((false, text))
        } else if since.elapsed() > Duration::from_secs(25) {
            Some((false, tr("VRChat has not answered yet. Look again in a moment: what went shows in the conversation.").to_string()))
        } else {
            None
        };
        if let Some((ok, words)) = outcome {
            if ok {
                self.social.draft.clear();
                self.social.attached = None;
                self.social_thumb = None;
                self.social_to_end = true;
            }
            self.social.sending = None;
            self.social.said = Some((to, ok, words, Instant::now()));
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
    }

    /// The service asks for N4N0's menu (the Action Menu's Menu toggle, the wake word): in VRChat's desktop mode, when the avatar's
    /// screen does not take it (none, or one hidden with N4N0's bot), it is All tools here, the desktop's N4N0 menu, on the sheet
    /// beside VRChat's menu while one is open (the Action Menu that just asked, or the Quick Menu); a toggle closes it again. The
    /// service is told it shows, as the SteamVR overlay's menu tells it in VR, so the Menu toggle stays on, and told it closed when
    /// the sheet or VRChat's menu goes. Called every turn, with or without panels.
    pub fn serve_menu(&mut self, snap: &Snapshot) {
        let request = snap.n4n0.menu_request;
        let asked = self.request_seen.is_some_and(|seen| seen != request);
        self.request_seen = Some(request);
        // One host at a time: in VRChat's desktop mode this, in VR the SteamVR overlay's menu (`overlay::menu`).
        let desktop = desktop_serves_menu_request(snap);
        let menu_sheet = |sheet: Option<Sheet>| matches!(sheet, Some(Sheet::All | Sheet::Menu | Sheet::Results));
        if asked && desktop && !crate::overlay::menu::on_avatar_screen(snap) {
            crate::mismatch::menu_event(&format!("desktop menu request source {:?} toggle {} prior_open {}", snap.n4n0.menu_source, snap.n4n0.menu_toggle, menu_sheet(self.facts.sheet))); // i18n: not shown (diagnostics)
            if menu_sheet(self.facts.sheet) && snap.n4n0.menu_toggle {
                self.close_sheet();
            } else if menu_sheet(self.facts.sheet) {
                self.unhide();
                self.serving = true;
            } else if self.open.is_some() && self.takeover_place.is_some() {
                self.open_sheet(Sheet::All, mark("All tools"), snap);
                self.serving = menu_sheet(self.facts.sheet);
            }
        }
        // The avatar's screen took N4N0's menu (its bot shown again with an older N4N0): the sheet that served it goes, the screen has it.
        if self.serving && crate::overlay::menu::on_avatar_screen(snap) && menu_sheet(self.facts.sheet) {
            self.close_sheet();
        }
        if self.open.is_none() || !menu_sheet(self.facts.sheet) || !desktop || crate::overlay::menu::on_avatar_screen(snap) {
            self.serving = false;
        }
        self.report_menu();
    }

    /// `AvatarGun/Choose` pressed on the avatar: the picker opens here, once. While these panels are not up (VRChat's menu
    /// closed) it waits for them a little, as a page the assistant asked for does.
    pub fn serve_avatar_gun(&mut self, snap: &Snapshot) {
        const WAITS: std::time::Duration = std::time::Duration::from_secs(45);
        let asked = snap.avatar_gun.choose;
        let Some(seen) = self.gun_choose_seen else {
            self.gun_choose_seen = Some(asked);
            return;
        };
        if seen == asked || !orbiters_core::osc::VRCHAT_RUNS_HERE {
            return;
        }
        if self.open.is_none() || self.takeover_place.is_none() {
            match self.gun_choose_wait {
                Some((n, since)) if n == asked && since.elapsed() > WAITS => self.gun_choose_seen = Some(asked),
                Some((n, _)) if n == asked => {}
                _ => self.gun_choose_wait = Some((asked, Instant::now())),
            }
            return;
        }
        self.gun_choose_seen = Some(asked);
        self.gun_choose_wait = None;
        if self.facts.sheet != Some(Sheet::AvatarGun) {
            let mut out = Pressed::default();
            self.act(Action::AvatarGun, snap, &mut out);
        } else {
            self.unhide();
        }
    }

    /// The assistant asked for a page (REQUEST20 6): it opens here as its own press opens it ([`Panels::act`]), once. While
    /// these panels are not up (VRChat's menu closed) it waits for them a little; the window's pages are the window's.
    pub fn serve_assistant(&mut self, snap: &Snapshot) {
        /// How long an asked page waits for the panels to come up.
        const WAITS: std::time::Duration = std::time::Duration::from_secs(45);
        use orbiters_n4n0_core::intents::Page as P;
        // The request standing when these panels started is an old one.
        let Some(seen) = self.assistant_seen else {
            self.assistant_seen = Some(snap.n4n0.assistant.open.as_ref().map_or(0, |o| o.id));
            return;
        };
        let Some(ask) = snap.n4n0.assistant.open.clone() else { return };
        if seen == ask.id || ask.page.on_window() {
            self.assistant_seen = Some(ask.id);
            return;
        }
        if self.open.is_none() || self.takeover_place.is_none() {
            match self.assistant_wait {
                Some((id, since)) if id == ask.id && since.elapsed() > WAITS => self.assistant_seen = Some(ask.id),
                Some((id, _)) if id == ask.id => {}
                _ => self.assistant_wait = Some((ask.id, Instant::now())),
            }
            return;
        }
        self.assistant_seen = Some(ask.id);
        self.assistant_wait = None;
        let action = match ask.page {
            P::AllTools => Action::All,
            P::Pictures => Action::Pictures,
            P::Worlds => Action::Worlds,
            P::Instances => Action::Page(Target::Instances),
            P::Youtube => Action::Page(Target::YouTube),
            P::VideoHistory => Action::VideoHistory,
            P::Ask => Action::Talk,
            P::MenuSettings => Action::Settings,
            P::Tracking => Action::Page(Target::Tracking),
            P::Microphones => Action::Page(Target::Microphones),
            P::FpsBooster => Action::Booster,
            P::Translation => Action::Translate,
            P::Music => Action::Page(Target::Music),
            P::Light => Action::Page(Target::Light),
            P::States => Action::Page(Target::States),
            P::Picture3d => Action::Page(Target::Photo),
            P::Calls => Action::Page(Target::Call),
            P::QrScanner => Action::Page(Target::Qr),
            P::Suggest => Action::Page(Target::Suggest),
            _ => return,
        };
        let mut out = Pressed::default();
        self.act(action, snap, &mut out);
        // A world's page: as a previous instance's row opens it (F10).
        if let (P::Worlds, Some((id, name)), Some(worlds)) = (ask.page, ask.world.as_ref(), self.stage.worlds.as_mut()) {
            worlds.open_world(id, name);
        }
    }

    /// Tells the service what N4N0's menu here is now (open, its keyboard), when that changed: open while it serves the service's request
    /// ([`Panels::serve_menu`]) or any text field of the overlay has focus ([`Panels::field_focused`]: physical keys then go to it).
    pub(super) fn report_menu(&mut self) {
        let social = self.facts.sheet == Some(Sheet::Social) && self.open.is_some();
        let keyboard = self.field_focused();
        let dictation = social && self.social.dictating.is_some() || self.facts.sheet == Some(Sheet::Problem) && self.open.is_some() && self.problem.dictating.is_some();
        // Called up by the person, or only open for its keyboard: the service listens at the first and never at the second.
        let called = self.serving;
        let state = (keyboard || called || dictation, dictation, keyboard, called);
        if self.reported.unwrap_or_default() != state {
            self.reported = Some(state);
            self.backend.n4n0(N4n0Command::MenuState { open: state.0, dictation: state.1, keyboard: state.2, called: state.3 });
        }
    }

    /// Whether any picture is due or any part still moving.
    pub fn busy(&self) -> bool {
        self.all().any(|p| p.dirty || !p.appear.settled()) || self.stage.host.dirty || (!self.is_empty() && self.stage.painter.busy())
    }

    /// Before a paint: the tab lit now. Another than at the last paint, the sheet up at both: its pill starts from the old one's place, so that no
    /// picture ever shows it arrived before it left. A sheet opening or closing, Reduce motion, the retro look, a screen's windows ([`Panels::in_windows`]), or a tab with no place: a cut.
    pub(super) fn follow_tab(&mut self) {
        let lit = panels::lit_tab(&self.facts).filter(|_| self.takeover.is_some());
        if lit == self.tab_seen {
            return;
        }
        let before = std::mem::replace(&mut self.tab_seen, lit);
        // Another tab pressed before the pill was home: it turns from where it is.
        let on_its_way = self.facts.tab_slide;
        let slide = match (before, lit, self.back_place) {
            (Some(before), Some(now), Some(back)) if self.elastic && !self.tab_cut && !panels::look::retro() => {
                panels::TabSlide::between(&self.facts, back.logical().x, before, now).map(|slide| on_its_way.map_or(slide, |rolling| slide.from_where(&rolling)))
            }
            _ => None,
        };
        if slide != self.facts.tab_slide {
            self.facts.tab_slide = slide;
            self.dirty_head();
        }
    }

    /// The pill's way along the head, a turn further: the head alone is painted for it.
    pub(super) fn step_tab(&mut self, dt: f32) {
        let Some(slide) = self.facts.tab_slide.as_mut() else { return };
        slide.at += dt / TAB_SLIDE;
        if slide.at >= 1.0 {
            self.facts.tab_slide = None;
        }
        self.dirty_head();
    }

    pub(super) fn dirty_head(&mut self) {
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
            panel.dirty = true;
        }
    }

    /// Moves each part's spring on.
    pub fn step_springs(&mut self, dt: f32) {
        self.step_tab(dt);
        let takeover_open = self.takeover.is_some();
        let quit_expanded = panels::quit_shown(&self.facts) && panels::quit_expand::expanded(&self.facts);
        let page_rects = [self.back_place.map(|p| p.rect), self.takeover_place.map(|p| p.rect)];
        let peek = self.peek;
        for panel in &mut self.list {
            if matches!(panel.zone, Zone::QmCaption | Zone::WheelCaption | Zone::CameraCaption) {
                let caption = if panel.zone == Zone::QmCaption && quit_expanded {
                    false
                } else if !takeover_open {
                    true
                } else if panel.zone != Zone::QmCaption {
                    false
                } else {
                    !page_rects.into_iter().flatten().any(|r| r.intersects(panel.placed.rect))
                };
                panel.shown = caption && !peek;
            }
            panel.appear.step(dt);
        }
        if let Some(panel) = self.takeover.as_mut() {
            panel.appear.step(dt);
        }
        self.step_lists(dt, self.turn_at.unwrap_or_else(Instant::now));
    }

    /// Each list's turn, whatever is painted ([`elastic::Scroller::frame`]): a trackpad's scroll ends when its momentum does, when the fingers left with none to follow,
    /// or when nothing more came of it; a list that nothing holds goes on by itself (thrown, to where its wheel sent it, or past an end home by its spring); and each
    /// scroll's line for `vr-test.log`. Worlds' own list too: its spring moved only when its page was painted for another reason, and a list let go past its end stood
    /// there until something else of the page changed (Enzo, on 0.3.13-dev.13: "the scroll getting stuck at the stretch position").
    pub(super) fn step_lists(&mut self, dt: f32, now: Instant) {
        let mut lines = Vec::new();
        if self.facts.sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                lines.extend(worlds.step_list(now));
            }
        }
        // (a picture shown large leaves the list under it where it was: its own ends are not those of what shows)
        let max = match self.facts.sheet {
            Some(sheet) => {
                let opened = self.facts.opened.take();
                let max = panels::max_scroll(sheet, &self.facts);
                self.facts.opened = opened;
                max
            }
            None => 0.0,
        };
        let holder = if self.drag.is_some() {
            elastic::Holder::Button
        } else if self.facts.opened.is_some() {
            elastic::Holder::Picture
        } else {
            elastic::Holder::Nothing
        };
        let span = Span { max, length: self.facts.sheet.map_or(500.0, |sheet| panels::list_length(sheet, &self.facts)), elastic: self.elastic };
        let (free, line) = self.scroller.frame(self.facts.gallery_scroll, self.throw, span, holder, now);
        lines.extend(line);
        // A list thrown goes on, slowing, past its end and back; or it glides to where its wheel sent it. Only its page paints.
        // A picture shown large leaves the list where it was. Under the fingers, it is where they have it.
        if free {
            let was = self.facts.gallery_scroll;
            let moving = self.throw != 0.0;
            (self.facts.gallery_scroll, self.throw, self.gallery_to) = list_scroll::glide(was, self.throw, self.gallery_to, max, dt, self.elastic, &mut self.wheel_bounce);
            // Come to rest: with its first row whole.
            if moving && self.throw == 0.0 {
                if let Some(sheet) = self.facts.sheet {
                    self.gallery_to = panels::snap_scroll(sheet, &self.facts, self.facts.gallery_scroll);
                }
            }
            if self.facts.gallery_scroll != was {
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
        }
        if self.trace_scrolls {
            for line in lines {
                crate::overlay::vr_log::line(&line);
            }
        }
    }
}
