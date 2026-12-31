//! Pointer hover, press, release, cancel, and panel action dispatch.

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
    /// A pointer on a part (`on`: its index in [`Panels::all`], and where in units), or on none.
    pub fn hover(&mut self, on: Option<(usize, Pos2)>) {
        let count = self.list.len();
        let (sheet, desktop, stale) = (self.facts.sheet, self.facts.desktop, self.stage.stale);
        // As the page's picture shows it: with its keys or without.
        let no_keys = self.stage.presented_scene.as_ref().and_then(|s| s.hides_keys()).unwrap_or(self.facts.no_page_keys());
        let mut worlds_hover = None;
        let mut on_zone = None;
        self.header_pointer = on.filter(|(at, _)| self.list.get(*at).is_some_and(|p| p.zone == Zone::SheetBack)).map(|(_, p)| p);
        self.sheet_pointer = on.filter(|(at, _)| *at == count).map(|(_, p)| p);
        if sheet == Some(Sheet::Social) {
            self.social_follow_pointer();
        }
        // The gallery's tile a laser is on, in a headset: its 3D picture's buttons come on it (batch 1201 B).
        let tile = self
            .sheet_pointer
            .filter(|_| sheet == Some(Sheet::Pictures) && self.worlds_here && !desktop && self.facts.opened.is_none() && self.facts.gallery_set.is_none() && !stale)
            .and_then(|p| panels::gallery_tile_at(&self.facts, p));
        if tile != self.facts.gallery_pointed {
            self.facts.gallery_pointed = tile;
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        if let (Some(clip), Some(p)) = (&mut self.clip, self.sheet_pointer) {
            if clip.drag(p.x) { self.dirty_takeover(); }
        }
        if let (Some(from), Some(p), Some(view)) = (self.turning, self.sheet_pointer, &self.sheet_view) {
            view.turn(p.x - from.x, p.y - from.y);
            self.turning = Some(p);
        }
        if let (Some(_), Some(p)) = (self.seeking, self.sheet_pointer) {
            self.seeking = panels::timeline_fraction(&self.facts, p.x).or(self.seeking);
        }
        // The volume's level follows the pointer while held, and is set as it goes, ten times a second at most.
        if let (Some(_), Some(p)) = (self.volume_held, self.sheet_pointer) {
            if let Some(percent) = panels::volume_at(&self.facts, p.x) {
                self.volume_held = Some(percent);
                if self.volume_sent.is_none_or(|(sent, at)| sent != percent && at.elapsed() >= VOLUME_EVERY) {
                    self.volume_late = Some(percent);
                }
            }
        }
        if let (Some((which, _)), Some(p)) = (self.smoothing_held, self.sheet_pointer) {
            self.smoothing_held = Some((which, panels::smoothing_at(p.x)));
        }
        if let (Some(_), Some(p)) = (self.booster_held, self.sheet_pointer) {
            self.booster_held = Some(panels::booster_level_at(p.x));
        }
        // All of it is painted for each colour: as fast as it can be seen to follow, and no faster.
        if let (Some((was, when)), Some(p)) = (self.hue_held, self.sheet_pointer) {
            let colour = panels::hue_at(p.x);
            if colour != was && when.elapsed() >= HUE_EVERY {
                self.show_hue(colour);
            }
        }
        if let (Some(drag), Some(p), Some(sheet)) = (self.drag.as_mut(), self.sheet_pointer, self.facts.sheet) {
            let now = self.turn_at.unwrap_or_else(Instant::now);
            let to = if drag.bar {
                let to = panels::scroll_from_bar(sheet, &self.facts, p.y);
                drag.measure(to, now);
                Some(to)
            } else {
                drag.follow(p.y, panels::max_scroll(sheet, &self.facts), panels::list_length(sheet, &self.facts), self.elastic, now)
            };
            if let Some(to) = to {
                if to != self.facts.gallery_scroll {
                    self.scroller.dragged(to - self.facts.gallery_scroll, now);
                }
                self.gallery_to = to;
                self.facts.gallery_scroll = to;
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
        }
        // On the page over the camera: where, on it.
        let on_web = on.and_then(|(i, p)| self.list.get(i).filter(|panel| panel.zone == Zone::CameraWeb).map(|panel| (p, panel.logical)));
        if let Some(web) = self.web.as_mut() {
            web.point(on_web);
        }
        for (i, panel) in self.list.iter_mut().chain(self.takeover.iter_mut()).enumerate() {
            panel.pointer = on.filter(|(at, _)| *at == i).map(|(_, p)| p);
            let hover = on.filter(|(at, _)| *at == i).and_then(|(_, p)| {
                on_zone = Some(panel.zone);
                // The page left, still seen while the next one is painted: its targets are not the next page's.
                if stale && matches!(panel.zone, Zone::Takeover | Zone::SheetBack) {
                    return None;
                }
                if i == count {
                    match sheet {
                        Some(Sheet::Menu) => {
                            let menu = self.stage.presented_scene.as_ref().and_then(|s| s.menu()).unwrap_or(&self.stage.host.menu);
                            let recent_count = self.history.videos().map_or(0, |v| v.len().min(panels::history_sheet::RECENT_MAX));
                            if panels::states_sheet::on_states(menu) {
                                panels::states_sheet::menu_hit(menu, self.facts.deleting_state.as_deref(), p)
                            } else if let Some(hit) = panels::history_sheet::menu_hit(menu, no_keys, recent_count, self.facts.video_cacher, p) {
                                // YouTube's History button & empty-query recent videos (before the KEYS_TOP filter).
                                Some(hit)
                            } else if no_keys && menu.shows_keyboard() && p.y >= KEYS_TOP {
                                None
                            } else {
                                let page = layout::shown(menu);
                                layout::hit_pointable(page, menu, p.x, p.y).map(|(element, _)| element)
                            }
                        }
                        Some(Sheet::Worlds) => {
                            worlds_hover = Some((p.x, p.y));
                            None
                        }
                        _ => panels::hit(&panel.items, p),
                    }
                } else {
                    panels::hit(&panel.items, p)
                }
            });
            if hover != panel.hover {
                panel.hover = hover;
                panel.dirty = true;
                if i == count {
                    self.stage.host.dirty = true;
                }
            }
        }
        if sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.hover_alone(worlds_hover);
            }
        }
        if let (Some(Sheet::Launcher | Sheet::Arrange), Some(page)) = (sheet, self.launcher.as_mut()) {
            page.point(self.sheet_pointer.filter(|_| !stale));
        }
        // A second ring blooms from its cell.
        let was = self.bloom.open();
        let group = self.bloom.step(on_zone, Instant::now());
        let live = !self.facts.desktop || group.is_some();
        let self_peek = self.peek;
        for panel in &mut self.list {
            if let Some(of) = panel.zone.group() {
                let show = group == Some(of);
                if panel.shown != show {
                    panel.shown = show && !self_peek;
                    if show {
                        let order = of.cells().iter().position(|z| *z == panel.zone).unwrap_or(0);
                        panel.appear = Appear::new(order, live);
                    }
                }
            }
        }
        // Its cell stays lit while its ring is out.
        let bloomed = group.map(|g| g.parent());
        if bloomed != self.facts.bloomed {
            self.facts.bloomed = bloomed;
            for panel in self.list.iter_mut().filter(|p| Some(p.zone) == bloomed || Some(p.zone) == was.map(|g| g.parent())) {
                panel.dirty = true;
            }
        }
        // VRChat reacts to where the pointer is only while it is on what hides it.
        let on_parts = on.is_some();
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetHint) {
            panel.shown = on_parts && !self.peek;
        }
        // The caption says what is pointed at.
        let pointed = self.list.iter().find_map(|p| p.hover.and_then(|i| p.items.get(i)).map(|item| item.action)).or_else(|| self.takeover.as_ref().filter(|_| matches!(sheet, Some(Sheet::All | Sheet::Pictures))).and_then(|p| p.hover.and_then(|i| p.items.get(i)).map(|item| item.action)))
            // History on YouTube's search is an icon, and the 3 recently watched rows copy/play on one press.
            .or_else(|| {
                (sheet == Some(Sheet::Menu)).then(|| {
                    let h = self.takeover.as_ref().and_then(|p| p.hover)?;
                    if h == panels::history_sheet::ON_MENU {
                        Some(Action::VideoHistory)
                    } else if h == panels::states_sheet::KEEP_POSE_HIT {
                        Some(Action::KeepPoseToggle)
                    } else {
                        panels::history_sheet::recent_index(h).map(Action::HistoryCopy)
                    }
                }).flatten()
            });
        if pointed != self.facts.pointed {
            self.facts.pointed = pointed;
            self.caption_dirty();
        }
    }

    /// Whether the pointer is on something that can be pressed: where a click is heard, whatever the press then does.
    pub(super) fn on_something(&self) -> bool {
        let is_something = |panel: &Panel| panel.hover.and_then(|i| panel.items.get(i)).is_some_and(|item| item.action != Action::Idle);
        if self.list.iter().any(is_something) {
            return true;
        }
        match self.facts.sheet {
            Some(Sheet::Worlds) => self.stage.worlds.as_ref().is_some_and(Worlds::points_at_something),
            Some(Sheet::Menu) => self.takeover.as_ref().is_some_and(|p| p.hover.is_some()),
            Some(_) => self.takeover.as_ref().is_some_and(is_something),
            None => false,
        }
    }

    /// The pointer's button went down on what it hovers. Every press on something clicks, here and only here, so that nothing new can forget it (Enzo): lists that wait to see if a press is a
    /// drag, sheets, N4N0's pages and the world's panel alike.
    pub fn press(&mut self, snap: &Snapshot) -> Pressed {
        let on_something = self.on_something();
        // An action already earned and not yet run keeps the facts it was pressed on.
        self.keep_earned();
        self.pressed_facts = self.list.iter().chain(self.takeover.iter()).find(|p| p.hover.is_some()).and_then(|p| p.displayed.clone()).or_else(|| self.stage.presented.as_ref().map(|(_, facts, _)| facts.clone()));
        self.pressed_at = None;
        let mut out = self.press_what(snap);
        self.backspace_pressed();
        // Only what this press opened comes out of it: a sheet opened later (a request of the service's, a view taken back) comes as it did.
        self.pressed_at = None;
        if self.drag.is_none() { self.pressed_facts = None; }
        // The button has the list now: whatever the trackpad was doing is over (a thumb resting on a MacBook's says so, and lifts seconds later).
        if self.drag.is_some() { self.scroller.taken(); }
        out.clicked |= on_something;
        out
    }

    pub(super) fn web_picture_is_current(&self) -> bool {
        !self.stage.async_pages || self.action_facts().camera.web.as_ref().map(|w| &w.url) == self.web.as_ref().map(|w| &w.url)
    }

    pub(super) fn action_facts(&self) -> &Facts {
        self.pressed_facts.as_deref().or_else(|| self.stage.presented.as_ref().map(|(_, f, _)| f.as_ref())).unwrap_or(&self.facts)
    }

    /// The question on the Ask page's picture that shows, and whose it is.
    pub(super) fn ask_presented(&self) -> Option<(u64, u64)> {
        let page = self.takeover.as_ref().filter(|p| p.shown && self.n4n0_open())?;
        let facts = page.displayed.as_deref().or_else(|| self.stage.presented.as_ref().map(|(_, f, _)| f.as_ref()))?;
        (facts.sheet == Some(Sheet::Social) && facts.social.open == panels::SocialKey::N4n0).then_some(facts.talk_question_id.map(|q| (facts.talk_epoch, q)))?
    }

    /// N4N0 is told, once, of a question whose card is on the picture the last turn showed: from here on what is said or
    /// pressed on the Ask page can answer it (verify3-r21 B3).
    pub(super) fn say_presented(&mut self) {
        let shown = self.ask_presented();
        if shown.is_some() && shown != self.asked_shown {
            if let Some((epoch, question)) = shown {
                let stamp = orbiters_n4n0::Stamp { epoch, question: Some(question), surface: orbiters_n4n0::Surface::Overlay, seq: orbiters_n4n0::next_input() };
                self.backend.n4n0(N4n0Command::Presented { stamp: Some(stamp) });
            }
        }
        self.asked_shown = shown;
    }

    /// The stamp of a press on the Ask page: what the picture pressed showed.
    pub(super) fn ask_stamp(&self) -> Option<orbiters_n4n0::Stamp> {
        let facts = self.action_facts();
        Some(orbiters_n4n0::Stamp { epoch: facts.talk_epoch, question: facts.talk_question_id, surface: orbiters_n4n0::Surface::Overlay, seq: orbiters_n4n0::next_input() })
    }

    pub(super) fn press_what(&mut self, snap: &Snapshot) -> Pressed {
        let mut out = Pressed::default();
        // In front of everything, what the sheet shows takes it.
        match self.facts.sheet {
            Some(Sheet::Worlds) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    if worlds.press_alone() {
                        out.clicked = true;
                        return out;
                    }
                }
            }
            // Home: its own buttons, pressed as the laser is on them now.
            Some(Sheet::Launcher | Sheet::Arrange) if self.sheet_pointer.is_some() => {
                if let Some(page) = self.launcher.as_mut() {
                    page.press();
                }
                return out;
            }
            // YouTube's History on its search (REQUEST19 2): not one of the menu's elements, the overlay's own.
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover) == Some(panels::history_sheet::ON_MENU) => {
                crate::usage::press(&usage_name(&Action::VideoHistory));
                out.clicked = true;
                self.act(Action::VideoHistory, snap, &mut out);
                return out;
            }
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover) == Some(panels::history_sheet::INSTALL_HIT) => {
                if panels::history_sheet::on_search(&self.stage.host.menu) {
                    if snap.video_cacher.can_install() {
                        self.backend.install_video_cacher();
                        out.clicked = true;
                    } else if snap.video_cacher.can_stop() {
                        self.backend.stop_download(crate::controller::downloads::VIDEO_CACHER);
                        out.clicked = true;
                    }
                }
                return out;
            }
            // "Keep my pose" on the Avatar state sheet.
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover) == Some(panels::states_sheet::KEEP_POSE_HIT) => {
                crate::usage::press(&usage_name(&Action::KeepPoseToggle));
                out.clicked = true;
                self.act(Action::KeepPoseToggle, snap, &mut out);
                return out;
            }
            // Recently watched video suggestion on empty YouTube search: one press plays (copies link).
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover).and_then(panels::history_sheet::recent_index).is_some() => {
                let i = self.takeover.as_ref().and_then(|p| p.hover).and_then(panels::history_sheet::recent_index).unwrap();
                crate::usage::press(&usage_name(&Action::HistoryCopy(i)));
                out.clicked = true;
                self.act(Action::HistoryCopy(i), snap, &mut out);
                self.stage.host.dirty = true;
                return out;
            }
            Some(Sheet::Menu) => {
                if let Some(panel) = self.takeover.as_mut() {
                    if let Some(element) = panel.hover {
                        let host = &mut self.stage.host;
                        let shown = self.stage.presented_scene.as_ref().and_then(|s| s.menu()).unwrap_or(&host.menu);
                        let target = if panels::states_sheet::on_states(shown) {
                            if shown.page != host.menu.page
                                || !host.menu.open
                                || shown.states != host.menu.states
                                || shown.state_page != host.menu.state_page
                                || shown.states_ready != host.menu.states_ready
                            {
                                return out;
                            }
                            if let Some(i) = panels::states_sheet::delete_index(element) {
                                let Some(state) = shown.page_states().get(i) else { return out };
                                let Some(avatar) = snap.n4n0.states.avatar_id.as_ref() else { return out };
                                if !snap.n4n0.states.states.iter().any(|s| s.id == state.id) { return out; }
                                let confirm = self.deleting_state.take().is_some_and(|(who, id, at)| {
                                    who == *avatar && id == state.id && at.elapsed() < ARM_FOR
                                });
                                if confirm {
                                    self.backend.n4n0(N4n0Command::States {
                                        action: crate::state::StateAction::Delete { id: state.id.clone() },
                                        avatar: Some(avatar.clone()),
                                    });
                                } else {
                                    self.deleting_state = Some((avatar.clone(), state.id.clone(), Instant::now()));
                                }
                                host.dirty = true;
                                out.clicked = true;
                                return out;
                            }
                            self.deleting_state = None;
                            panels::states_sheet::hit_target(shown, element)
                        } else {
                            let page = layout::shown(shown);
                            page.elements
                                .get(element)
                                .filter(|_| menu_press_compatible(shown, &host.menu, element))
                                .map(|e| e.target)
                        };
                        if let Some(target) = target {
                            panel.pressed = Some(element);
                            out.clicked = true;
                            crate::usage::press(&crate::usage::stable_name(&format!("Menu({target:?})")));
                            let was_keyboard = host.menu.shows_keyboard();
                            let effects = host.press(target);
                            let now_keyboard = host.menu.shows_keyboard();
                            let closing = host.effects(effects, snap, &self.backend) || !host.menu.open;
                            host.dirty = true;
                            if closing {
                                let _ = host;
                                self.close_sheet();
                            } else if target == Target::Field || (!was_keyboard && now_keyboard) {
                                let _ = host;
                                self.menu_typing = true;
                                self.report_menu();
                                self.dirty_takeover();
                            } else if !now_keyboard {
                                let _ = host;
                                self.menu_typing = false;
                                self.report_menu();
                            }
                        }
                        return out;
                    }
                }
            }
            _ => {}
        }
        let mut action = None;
        let mut look = None;
        let mut from = None;
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if let Some(i) = panel.hover {
                panel.pressed = Some(i);
                panel.dirty = true;
                action = panel.items.get(i).map(|item| item.action);
                look = panel.items.get(i).map(|item| item.look);
                from = Some(panel.zone);
                self.pressed_at = panel.items.get(i).map(|item| panel.placed.rect.min + item.rect.center().to_vec2() * panel.placed.unit);
                break;
            }
        }
        // Counted where it is pressed, except a press in a list that may yet be a drag: that one when it is let go (`pressed_late`).
        if let Some(pressed) = action {
            let waits = matches!((self.facts.sheet, &look), (Some(sheet), Some(look)) if panels::may_drag(sheet, look, &self.facts));
            if !waits && pressed != Action::Idle {
                crate::usage::press(&usage_name(&pressed));
            }
        }
        // A tool's tile or tab pressed while its page is open closes it, and VRChat's menu is there again under it (Enzo, 2026-11-11). Only a tool's own tile or tab:
        // what is pressed on the page goes on as it does.
        if let (Some(action), Some(zone)) = (action, from) {
            let a_tool = zone == Zone::SheetBack || zone == Zone::QmStrip || Zone::WING.contains(&zone) || zone.ring().is_some();
            if a_tool && panels::tool_is_open(&self.facts, action) {
                out.clicked = true;
                self.close_sheet();
                return out;
            }
        }
        if let Some(bar @ (Action::ClipSeek | Action::ClipVolume)) = action {
            if let (Some(clip), Some(p), Some(rect)) = (&mut self.clip, self.sheet_pointer,
                self.takeover.as_ref().and_then(|page| page.items.iter().find(|i| i.action == bar)).map(|i| i.rect)) {
                clip.begin(bar, rect, p.x);
                out.clicked = true;
            }
            return out;
        }
        // A capture turning on the sheet: dragged, it turns as the hand does.
        if matches!(look, Some(panels::Look::BigPicture(_))) {
            if let (Some(view), Some(p)) = (&self.sheet_view, self.sheet_pointer) {
                view.hold(true);
                self.turning = Some(p);
            }
            return out;
        }
        // A list's own empty space can be dragged too.
        if look.is_none() && self.facts.opened.is_none() && self.sheet_pointer.is_some() && self.facts.sheet.is_some_and(|sheet| matches!(sheet, Sheet::Pictures | Sheet::Instances | Sheet::Results | Sheet::VideoHistory | Sheet::Social) || sheet == Sheet::All && panels::max_scroll(sheet, &self.facts) > 0.0) {
            self.throw = 0.0;
            self.drag = Some(Drag::new(self.facts.gallery_scroll, None, false));
            return out;
        }
        // Along the bar of colours: seen as it moves, saved when let go.
        if action == Some(Action::Set(panels::Pick::Hue)) {
            if let Some(p) = self.sheet_pointer {
                self.show_hue(panels::hue_at(p.x));
            }
            return out;
        }
        // Along a smoothing slider: seen as it moves, saved when let go.
        if let Some(Action::Set(panels::Pick::SmoothingBar(which))) = action {
            if let Some(p) = self.sheet_pointer {
                // Only in a build the VR sandbox started: its press script reads it (camera-layout-9); a person's log does not get it.
                if self.smoothing_held.is_none() && crate::steamvr_start::sandbox_test_app() {
                    crate::overlay::vr_log::line(&format!("sheet: smoothing {which:?} held at {} ms", panels::smoothing_at(p.x))); // i18n: not shown (a log's line)
                }
                self.smoothing_held = Some((which, panels::smoothing_at(p.x)));
            }
            return out;
        }
        // Across the FPS booster's stops: seen as it moves, chosen when let go.
        if let Some(Action::Set(panels::Pick::Booster(panels::BoosterPick::Level(level)))) = action {
            self.booster_held = Some(self.sheet_pointer.map_or(level, |p| panels::booster_level_at(p.x)));
            return out;
        }
        // The volume's level: grabbed where pressed, set as it is dragged and where it is let go (as the timeline is held).
        if action == Some(Action::VolumeBar) {
            if let Some(percent) = self.sheet_pointer.and_then(|p| panels::volume_at(&self.facts, p.x)) {
                self.volume_held = Some(percent);
                self.volume_late = Some(percent);
            }
            return out;
        }
        // Along what plays: where it is held, and moved there when let go.
        if action == Some(Action::Timeline) {
            if let Some(p) = self.sheet_pointer {
                self.seeking = panels::timeline_fraction(&self.facts, p.x);
            }
            return out;
        }
        // The scroll bar goes where the pointer is.
        if action == Some(Action::ScrollBar) {
            self.throw = 0.0;
            self.drag = Some(Drag::new(self.facts.gallery_scroll, None, true));
            return out;
        }
        // In a list a press waits: it may be a drag, of the list and not of what it began on.
        if let (Some(sheet), Some(look)) = (self.facts.sheet, look) {
            if panels::may_drag(sheet, &look, &self.facts) {
                self.throw = 0.0;
                self.drag = Some(Drag::new(self.facts.gallery_scroll, action, false));
                return out;
            }
        }
        let Some(action) = action else { return out };
        // The share buttons and the chooser act when let go on what was pressed ([`Panels::release`]).
        if commits_on_release(action) {
            self.share_held = Some(action);
            return out;
        }
        self.act(action, snap, &mut out);
        out
    }

    pub(super) fn stop_clip(&mut self) {
        if self.clip.take().is_some() {
            self.facts.opened = None;
            self.facts.clip = None;
            self.stage.cache.retain(|f| f.facts.clip.is_none());
            self.dirty_takeover();
        }
    }

    /// The capture turning on the sheet goes, and all it holds with it.
    pub(super) fn stop_sheet_view(&mut self) {
        self.sheet_view = None;
        self.view_texture = None;
        self.view_frame = None;
        self.turning = None;
    }

    /// Shows tile `n` on the sheet, large: a capture turning in 3D, on the desktop too, as a press shows it in 3D; a picture as it is.
    pub(super) fn open_tile(&mut self, n: usize, snap: &Snapshot) {
        let Some(recent) = self.recents.tile(n) else { return };
        self.clip = (recent.kind() == panels::RecentKind::Video).then(|| clip::Playback::open(recent.key.clone()));
        self.facts.clip = self.clip.as_ref().map(|c| c.info.clone());
        self.sheet_view = (recent.kind() == panels::RecentKind::Capture).then(|| sheet_view::SheetView::open_on(recent.key.clone(), !snap.settings.reduce_motion, self.straight));
        self.view_texture = None;
        self.view_frame = None;
        self.view_state = None;
        self.view_plate.clear();
        self.facts.opened = Some(n);
        self.recents.big = None;
        if self.clip.is_none() { self.recents.open_big(n); }
        self.gallery_dirty();
    }

    /// The capture in folder `dir` on the sheet, in 3D or how far that is: its gallery opens, and it on that as soon as the list has it (one just taken may be
    /// newer than the list is).
    pub(super) fn show_capture(&mut self, dir: PathBuf, snap: &Snapshot) {
        self.social_picking = false;
        self.open_sheet(Sheet::Pictures, panels::MEDIA, snap);
        self.facts.opened = None;
        self.stop_sheet_view();
        self.to_show = Some((dir, Instant::now()));
        self.follow_to_show(snap);
    }

    /// The capture asked for by [`Panels::show_capture`], once the gallery has it.
    pub(super) fn follow_to_show(&mut self, snap: &Snapshot) {
        let Some((dir, asked)) = self.to_show.clone() else { return };
        if self.facts.sheet != Some(Sheet::Pictures) || self.facts.opened.is_some() || asked.elapsed() > SHOWS_WITHIN {
            self.to_show = None;
            return;
        }
        // By its folder's name: the service and this list may write the way to it differently.
        let Some(i) = self.recents.loaded.iter().position(|r| r.session && r.key.file_name() == dir.file_name()) else { return };
        let Some(at) = self.recents.loaded[i].at else {
            // Left out by what the gallery was last asked to show.
            if self.facts.gallery_filter != panels::GalleryFilter::All || self.recents.set.is_some() {
                self.facts.gallery_filter = panels::GalleryFilter::All;
                self.facts.gallery_set = None;
                self.recents.set = None;
                self.gallery_dirty();
            }
            return;
        };
        if self.recents.tile(at).is_some_and(|r| r.key == self.recents.loaded[i].key) {
            self.to_show = None;
            self.open_tile(at, snap);
        } else {
            // One of several of its place, under one tile: that opens first.
            self.act(Action::Capture(at), snap, &mut Pressed::default());
        }
    }

    /// Something pressed on the FPS booster's sheet. The level is a setting like any other, so that the window shows it too;
    /// the rest goes to the service, through which it reaches whatever does it.
    pub(super) fn booster_pick(&mut self, pick: panels::BoosterPick, snap: &Snapshot) {
        use crate::booster::Command;
        use orbiters_booster::engine::Request;
        use orbiters_booster::Level;
        use panels::BoosterPick as P;
        let level_patch = |level: Level| serde_json::json!({ "booster": { "level": level } });
        match pick {
            P::Level(Level::Avatars) if !snap.settings.booster.avatars_told => self.booster_asking = true,
            P::Level(level) => {
                self.booster_asking = false;
                self.backend.patch_settings(level_patch(level));
            }
            P::Understood => {
                self.booster_asking = false;
                self.backend.patch_settings(serde_json::json!({ "booster": { "level": Level::Avatars, "avatars_told": true } }));
            }
            P::StayOnPicture => {
                self.booster_asking = false;
                self.backend.patch_settings(level_patch(Level::Picture));
            }
            P::Details(on) => self.booster_details = on,
            P::Test(kind) => self.backend.booster(Command::Overlay(Request::TestAnyway(kind))),
            P::PutBack => self.backend.booster(Command::PutBack),
            P::OpenLogs => self.backend.booster(Command::OpenLogs),
            P::Done => {
                if let Some(item) = snap.booster.overlay.report.guide.item() {
                    self.backend.booster(Command::GuidedDone(item));
                }
            }
            P::Next => self.backend.booster(Command::Overlay(Request::GuidedNext)),
            P::Previous => self.backend.booster(Command::Overlay(Request::GuidedBack)),
            P::PutBackDone => self.backend.booster(Command::PutBackDone),
            P::HoldTest(on) => self.backend.booster(Command::Overlay(Request::HoldTestChange(on))),
            P::Crash => self.backend.booster(Command::Overlay(Request::SimulateCrash)),
            P::TestLoad(on) => self.backend.booster(Command::TestLoad(on)),
            P::Report => self.backend.booster(Command::WriteTestReport),
            P::StopTest => self.backend.booster(Command::Overlay(Request::StopTest)),
        }
    }

    /// Something chosen on the sheet of settings: saved as any setting is, in a field or two of its own, and seen at once.
    pub(super) fn set(&mut self, pick: panels::Pick, snap: &Snapshot) {
        use orbiters_core::settings::MenuLook;
        let retro = snap.settings.orbit.theme == MenuLook::Retro;
        let colour = |c: [u8; 3]| if retro { serde_json::json!({ "orbit": { "retro_color": c } }) } else { serde_json::json!({ "orbit": { "accent": c, "accent_own": true } }) };
        let patch = match pick {
            panels::Pick::Layout(layout) => serde_json::json!({ "orbit": { "layout": layout } }),
            // Where it shows: around VRChat's window, or in the headset (each kept apart).
            panels::Pick::PageSize(up) => {
                let size = snap.settings.orbit.page_size_step(self.facts.desktop, up);
                if self.facts.desktop { serde_json::json!({ "orbit": { "page_size_desktop": size } }) } else { serde_json::json!({ "orbit": { "page_size_vr": size } }) }
            }
            panels::Pick::Motion(motion) => serde_json::json!({ "orbit": { "vr_motion": motion } }),
            panels::Pick::Theme(theme) => serde_json::json!({ "orbit": { "theme": theme } }),
            panels::Pick::Rendering(rendering) => serde_json::json!({ "orbit": { "rendering": rendering } }),
            panels::Pick::Closing(effect) => serde_json::json!({ "orbit": { "closing": effect } }),
            panels::Pick::FireSwatch(i) => serde_json::json!({ "orbit": { "closing_color": orbiters_core::settings::OrbitSettings::FIRES[i] } }),
            panels::Pick::Pictures(keep) => serde_json::json!({ "orbit": { "retro_pictures": keep } }),
            panels::Pick::Swatch(i) => colour(panels::SWATCHES[i]),
            // Pressed and dragged: see `press`, `hover` and `release`.
            panels::Pick::Hue | panels::Pick::SmoothingBar(_) | panels::Pick::Booster(panels::BoosterPick::Level(_)) => return,
            panels::Pick::VoiceOn(on) => serde_json::json!({ "performance": { "record_mic": on } }),
            panels::Pick::Booster(pick) => {
                self.booster_pick(pick, snap);
                return;
            }
            panels::Pick::Space(pick) => match pick {
                panels::SpacePick::Ask(ask) => {
                    // Chosen where one chooses: how it goes is on the settings' first page.
                    if self.space_page == panels::SpacePage::Ways {
                        self.space_page = panels::SpacePage::Cards;
                    }
                    self.backend.vr_space(ask);
                    return;
                }
                panels::SpacePick::Page(page) => {
                    self.space_page = page;
                    return;
                }
                panels::SpacePick::Preset(preset) => preset.patch(),
                panels::SpacePick::Press(which, press) => crate::vr_space::buttons::choose(&snap.settings.vr_space, which, press),
                panels::SpacePick::Drag(on) => serde_json::json!({ "vr_space": { "drag": on } }),
                panels::SpacePick::Walk(on) => serde_json::json!({ "vr_space": { "walk": on } }),
                panels::SpacePick::Launching(on) => serde_json::json!({ "vr_space": { "launching": on } }),
                panels::SpacePick::Avatar(on) => serde_json::json!({ "avatar_in_vr": on }),
                panels::SpacePick::AvatarSpeaks(on) => serde_json::json!({ "avatar_in_vr_speaks": on }),
                panels::SpacePick::Show(place, on) => place.patch(&snap.settings, on),
                panels::SpacePick::WheelHand(hand, on) => snap.settings.orbit.wheel_hand_patch(hand, on),
                panels::SpacePick::Wrist(hand) => {
                    use orbiters_core::settings::Hand;
                    serde_json::json!({ "floating": { "watch_hand": if hand == 0 { Hand::Left } else { Hand::Right } } })
                }
                panels::SpacePick::Follow(on) => serde_json::json!({ "vr_space": { "follow": on } }),
            },
            panels::Pick::Smoothing(on) => serde_json::json!({ "tracking": { "enabled": on } }),
            panels::Pick::CalibrationCheck(on) => serde_json::json!({ "calibration_check": on }),
            panels::Pick::SplatTimings(on) => serde_json::json!({ "splat_timings": on }),
            // Asked of the camera's turn through the fits' file, as the window's Settings asks it: it begins where the tools show next in VR.
            panels::Pick::LineUpCamera => {
                let mut fits = crate::camera_fits::Fits::load();
                if !fits.line_up_asked {
                    fits.line_up_asked = true;
                    fits.save();
                }
                return;
            }
            panels::Pick::SmoothingReset => orbiters_core::settings::OrbitSettings::smoothing_reset_patch(),
            panels::Pick::Translate(pick) => {
                use panels::TranslatePick;
                match pick {
                    // On the desktop, On is also the desktop's own: VRChat's window is read from then on (verify2-r15 S3).
                    TranslatePick::On(on) if self.facts.desktop => serde_json::json!({ "translate": { "enabled": on, "window_on": on } }),
                    TranslatePick::On(on) => serde_json::json!({ "translate": { "enabled": on } }),
                    TranslatePick::Provider(p) => serde_json::json!({ "translate": { "provider": p } }),
                    TranslatePick::Into(after) => serde_json::json!({ "translate": { "target": panels::target_after(&crate::overlay::translate::target(&snap.settings), after) } }),
                    TranslatePick::KeepEnglish(keep) => serde_json::json!({ "translate": { "keep_english": keep } }),
                    TranslatePick::Show(show) => serde_json::json!({ "translate": { "show": show } }),
                    TranslatePick::Camera(on) => serde_json::json!({ "translate": { "camera": on } }),
                    TranslatePick::Agree if self.facts.desktop => serde_json::json!({ "translate": { "orbiters_agreed_window": true } }),
                    TranslatePick::Agree => serde_json::json!({ "translate": { "orbiters_agreed": true } }),
                }
            }
            panels::Pick::Language(after) => crate::language::patch(panels::language_after(crate::language::chosen(&snap.settings), after)),
            panels::Pick::Sound(after) => {
                let now = snap.settings.vr_audio.output.as_ref();
                let at = now.and_then(|e| self.audio_outputs.iter().position(|o| o.id == e.id || o.name == e.name));
                let count = self.audio_outputs.len() + 1;
                // Leaving it as it is, then each device, round.
                let place = at.map_or(0, |i| i + 1);
                let next = if after { (place + 1) % count } else { (place + count - 1) % count };
                let output = next.checked_sub(1).and_then(|i| self.audio_outputs.get(i));
                serde_json::json!({ "vr_audio": { "output": output } })
            }
        };
        self.backend.patch_settings(patch);
    }

    /// What a press on `action` does.
    pub(super) fn act(&mut self, action: Action, snap: &Snapshot, out: &mut Pressed) {
        out.clicked = action != Action::Idle;
        // A tile pressed once waits for its own second press: anything else pressed lets it go.
        if !matches!(action, Action::QuitAll | Action::QuitStage(_) | Action::Update | Action::Idle) {
            self.armed = None;
        }
        // Whatever it sends is for the member the picture pressed showed.
        self.backend.shown(self.action_facts().talk_epoch, orbiters_n4n0::Surface::Overlay);
        // The way back (batch 1206, Enzo: "a lot of time it just closes the page and doesn't go back to the previous one"): whatever this press does, a
        // tile, a tab, a chip, a link on a page, if another screen shows after it, the one before is on the way back, by the press that shows it again
        // as it was. Until then only a list of openers counted, and a screen opened by any other press (All tools' Resources and Servers chips, the FPS
        // booster, Translation, a card's link) left nothing to come back to: Back closed the page.
        let before = self.screen();
        let back_to = self.reopens_now();
        self.act_on(action, snap, out);
        self.note_the_way(action, before, back_to);
    }

    /// The screen up: its sheet and name.
    pub(super) fn screen(&self) -> Option<(Sheet, String)> {
        self.facts.sheet.map(|sheet| (sheet, self.facts.sheet_title.clone()))
    }

    /// The press that shows the screen up now again as it is: on the way back when another screen comes after it ([`Panels::act`]). What it held
    /// (its scroll, the picture or world open on it, N4N0's page) is kept by [`Panels::keep_screen`] and comes back with it.
    pub(super) fn reopens_now(&self) -> Option<Action> {
        let sheet = self.facts.sheet?;
        Some(match sheet {
            Sheet::All => Action::All,
            Sheet::Pictures if self.social_picking => Action::SocialAttach,
            Sheet::Pictures => Action::Pictures,
            Sheet::Menu | Sheet::Results => Action::Page(page_target(&self.facts.sheet_title)?),
            Sheet::Worlds => Action::Worlds,
            Sheet::Instances => Action::Page(Target::Instances),
            Sheet::Settings => Action::Settings,
            Sheet::Tracking => Action::Page(Target::Tracking),
            Sheet::Mics => Action::Page(Target::Microphones),
            Sheet::Booster => Action::Booster,
            Sheet::Translate => Action::Translate,
            Sheet::VideoHistory => Action::VideoHistory,
            Sheet::AvatarGun => Action::AvatarGun,
            Sheet::PublicAvatars => Action::PublicAvatars,
            Sheet::Social => Action::SocialOpen(self.social.open),
            Sheet::ServiceStatus => Action::ServiceStatus,
            Sheet::Footprint => Action::Footprint,
            Sheet::FreeSpace => Action::FreeSpace,
            Sheet::Problem => Action::Problem,
            Sheet::Closing => Action::Closing,
            Sheet::Launcher => Action::Launcher,
            Sheet::Arrange => Action::ArrangeTools,
        })
    }

    pub(super) fn free_space_choice_now(&self, snap: &Snapshot) -> crate::parts::quick_clean::Choice {
        if self.free_space_choice_snap.as_ref() == Some(&snap.settings.quick_clean_choice) {
            if let Some(c) = &self.free_space_choice {
                return c.clone();
            }
        }
        snap.settings.quick_clean_choice.clone().unwrap_or_else(|| snap.quick_clean.default_choice())
    }

    pub(super) fn refresh_free_space_bytes(&mut self, snap: &Snapshot) {
        let now_day_secs = (time::OffsetDateTime::now_utc().unix_timestamp() / 86_400) * 86_400;
        let choice = self.free_space_choice_now(snap);
        // The live estimate (batch 1214): VRChat's downloads counted while it runs, as in the window.
        let bytes = snap.quick_clean.estimate(&choice, now_day_secs);
        let kept = if self.facts.sheet == Some(Sheet::FreeSpace) {
            snap.quick_clean.captures.iter().filter(|c| c.kept).count()
        } else {
            0
        };
        self.free_space_clean_key = Some(free_space_key(&snap.quick_clean, kept));
        self.free_space_choice_seen = Some(snap.settings.quick_clean_choice.clone());
        let prev_text = panels::free_space_chip_words(self.free_space_bytes);
        let next_text = panels::free_space_chip_words(bytes);
        self.free_space_bytes = bytes;
        self.facts.free_space_bytes = bytes;
        if prev_text != next_text {
            for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetCorner) {
                panel.dirty = true;
            }
        }
    }

    pub(super) fn set_free_space_choice(&mut self, snap: &Snapshot, choice: crate::parts::quick_clean::Choice) {
        self.free_space_choice_snap = Some(snap.settings.quick_clean_choice.clone());
        self.free_space_choice = Some(choice.clone());
        self.backend.patch_settings(serde_json::json!({ "quick_clean_choice": choice }));
        self.refresh_free_space_bytes(snap);
        self.dirty_takeover();
    }

    /// After a press: the screen that was goes on the way back when another one shows now (or the press opened another of the same sheet, as Social's
    /// conversation from the quick menu). Going back, or a press that put the way right itself, adds nothing; a closed sheet's way is gone with it.
    pub(super) fn note_the_way(&mut self, action: Action, before: Option<(Sheet, String)>, back_to: Option<Action>) {
        if std::mem::take(&mut self.navigated) || self.going_back {
            return;
        }
        let after = self.screen();
        if after.is_none() || before.is_none() {
            return;
        }
        let now = self.reopens_now();
        let moved = after != before || (Self::opens_a_screen(action) && now != back_to);
        let Some(back_to) = back_to.filter(|_| moved && now != back_to) else { return };
        // Only a screen that can be shown again; the same one twice in a row is one step.
        if self.trail.last() != Some(&back_to) {
            self.trail.push(back_to);
        }
        if self.trail.len() > TRAIL_MOST {
            self.trail.remove(0);
        }
    }

    pub(super) fn act_on(&mut self, action: Action, snap: &Snapshot, out: &mut Pressed) {
        if self.facts.before.is_some() && super::before::needs_vrchat(action) {
            return;
        }
        match action {
            // What there is to calibrate, to choose from.
            Action::Before(super::before::Pick::Trackers) => {
                self.open_page(Target::Tracking, snap);
                // (While one of them is under way the first page guides it.)
                self.space_page = if snap.steamvr.space.can_shake() { panels::SpacePage::Ways } else { panels::SpacePage::Cards };
                out.clicked = true;
            }
            Action::Before(pick) => {
                self.before_picked.push(pick);
                out.clicked = true;
            }
            Action::Back => self.go_back(snap, out),
            // By the menu's own press, so it does here what it does on N4N0's page: that says so, and offers Drop once it was copied.
            // Greyed where the avatar cannot drop a card (F3): pointed at, it says why; pressed, it does nothing, and above all does not mark the link copied
            // when the clipboard never had it.
            Action::PlayingLink(Target::DropPlaying) if !self.stage.host.menu.can_drop => self.drop_refused(snap),
            Action::PlayingLink(Target::DropPlaying) if self.drop_blocked(snap) => {}
            Action::PlayingLink(target) => {
                let host = &mut self.stage.host;
                // Drop link is beside Copy link on All tools: it drops in one press, as the menu's own Drop does once copied (without touching the clipboard).
                if target == Target::DropPlaying {
                    if let Some(video) = host.menu.media.as_ref().and_then(|m| m.video.clone()) {
                        host.menu.copied = Some(video);
                    }
                }
                let effects = host.press(target);
                let dropped = effects.iter().find_map(|e| if let Effect::Drop { link, .. } = e { Some(link.clone()) } else { None });
                host.effects(effects, snap, &self.backend);
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
                if let Some(link) = dropped {
                    self.drop_asked(link, snap);
                } else if target == Target::DropPlaying {
                    self.drop_said(tr("No card came out"), tr("Nothing from YouTube plays now."));
                }
            }
            Action::MicFor(on) => {
                self.facts.mic_use = on;
                self.dirty_takeover();
            }
            Action::MicPick(which) => self.mic_pick(which),
            Action::TalkMic => self.talk_mic(snap),
            Action::Worlds => {
                if self.worlds_here {
                    let kept = self.worlds_opened;
                    self.open_sheet(Sheet::Worlds, mark("Worlds in 3D"), snap);
                    self.worlds_opened = true;
                    if let Some(worlds) = self.stage.worlds.as_mut() {
                        worlds.set_moves(!snap.settings.reduce_motion);
                        // It keeps its search, its list and where it was. The first time it opens as ever.
                        if kept {
                            worlds.come_back(self.stage.host.menu.layout);
                        } else {
                            worlds.open_panel(self.stage.host.menu.layout);
                        }
                    }
                } else {
                    out.worlds = true;
                }
            }
            Action::All => self.open_sheet(Sheet::All, mark("All tools"), snap),
            Action::Launcher => self.open_sheet(Sheet::Launcher, super::launcher::TITLE, snap),
            Action::ArrangeTools => self.open_sheet(Sheet::Arrange, super::arrange_tools::TITLE, snap),
            Action::Arranging(panels::ArrangeDo::Look) => self.act(Action::Settings, snap, out),
            Action::Arranging(panels::ArrangeDo::Undo) => {
                if let Some(page) = self.launcher.as_mut() {
                    page.undo(&self.backend);
                }
            }
            Action::Arranging(panels::ArrangeDo::Done) => self.go_back(snap, out),
            Action::WidgetWorld(_) | Action::WidgetRun(_) | Action::WidgetAvatar(_) | Action::WidgetState(_) => self.act_on_widget(action, snap),
            Action::QuitCancel => {
                self.armed = None;
            }
            Action::QuitStage(stage) => {
                if self.armed.is_some_and(|(a, at)| a == Action::QuitAll && at.elapsed() < ARM_FOR)
                    && panels::quit_expand::running_in_headset(snap).has(stage)
                {
                    self.quit_selection.toggle(stage);
                    self.armed = Some((Action::QuitAll, Instant::now()));
                }
            }
            Action::QuitAll => {
                let second = self.armed.take().is_some_and(|(a, at)| a == action && at.elapsed() < ARM_FOR);
                // Under way and still cancellable: this press cancels it (batch 1202).
                if snap.quit_all.state.can_cancel() {
                    self.backend.cancel_quit();
                } else if second {
                    self.quit_selection = self.quit_selection.within(panels::quit_expand::running_in_headset(snap));
                    if self.quit_selection.any() {
                        self.backend.quit_everything(self.quit_selection);
                    }
                } else if !snap.quit_all.state.under_way() {
                    self.quit_selection = panels::quit_expand::running_in_headset(snap);
                    self.armed = Some((action, Instant::now()));
                }
            }
            // Never at one press: nobody in a game loses N4N0 to a press that missed its tile. The first asks, on the button itself.
            Action::Update => match crate::update_offer::now(&snap.update, self.update_asked.as_ref()) {
                Some((crate::update_offer::Kind::Ready, version)) => match self.armed.filter(|(a, at)| *a == action && at.elapsed() < ARM_FOR) {
                    // A trigger that bounced, or a finger's double tap, is the same press.
                    Some((_, at)) if at.elapsed() < FAST_WALK_AGAIN => out.clicked = false,
                    Some(_) => {
                        self.armed = None;
                        self.update_asked = Some(crate::update_offer::pressed(snap, version));
                        self.backend.updates(crate::ipc::UpdateAction::Restart { now: false });
                    }
                    None => self.armed = Some((action, Instant::now())),
                },
                _ => out.clicked = false,
            },
            // Round 5: their sheets, laid out for a laser (the page itself is one press further).
            Action::ServiceStatus => {
                self.open_sheet(Sheet::ServiceStatus, mark("VRChat servers"), snap);
                self.backend.vrchat_status(false);
            }
            Action::Footprint => {
                self.open_sheet(Sheet::Footprint, mark("Footprint"), snap);
                panels::footprint_sheet::watch(&*self.backend);
            }
            // A first-person video starts, or the video recording stops (batch 1214); shown in a headset by the capsule at the top
            // of the view, on a screen by the floating badge.
            // Record starts one, Stop stops the very video it showed: a press never does the other (REC-05).
            Action::RecordView => match snap.video_rec.state {
                crate::state::VideoRecState::Idle => {
                    self.video_asked = Some(Instant::now());
                    self.backend.view_video(!self.facts.desktop);
                }
                crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording => self.backend.stop_video(snap.video_rec.session),
                crate::state::VideoRecState::Stopping => out.clicked = false,
            },
            Action::Problem
            | Action::ProblemWhat(_)
            | Action::ProblemField
            | Action::ProblemMic
            | Action::ProblemPicture
            | Action::ProblemSend
            | Action::ProblemAgain
            | Action::ProblemType(_)
            | Action::ProblemKeysAway => self.problem_act(action, snap, out),
            Action::FreeSpace if self.facts.sheet == Some(Sheet::FreeSpace) => self.go_back(snap, out),
            Action::FreeSpace => {
                self.open_sheet(Sheet::FreeSpace, panels::free_space_sheet::TITLE, snap);
                if self.free_space_tab == panels::FreeSpaceTab::Move {
                    self.backend.look_pictures();
                }
                if snap.quick_clean.state == crate::parts::quick_clean::State::Unknown {
                    self.backend.quick_clean(crate::parts::quick_clean::Ask::Measure);
                }
            }
            Action::FreeSpaceTab(tab) => {
                if self.free_space_tab != tab {
                    if tab == panels::FreeSpaceTab::Move {
                        // Looked at once, in the background: where VRChat's pictures are and how many a press moves.
                        self.backend.look_pictures();
                    }
                    self.free_space_tab = tab;
                    self.facts.gallery_scroll = 0.0;
                    self.gallery_to = 0.0;
                    self.throw = 0.0;
                    self.dirty_takeover();
                }
            }
            Action::FreeSpaceSelectAll => {
                let mut choice = self.free_space_choice_now(snap);
                choice.ticked = snap.quick_clean.rows.iter().map(|r| r.id.clone()).collect();
                self.set_free_space_choice(snap, choice);
            }
            Action::FreeSpaceSelectNone => {
                let mut choice = self.free_space_choice_now(snap);
                choice.ticked.clear();
                self.set_free_space_choice(snap, choice);
            }
            Action::FreeSpaceToggleRow(i) => {
                if let Some(row) = snap.quick_clean.rows.get(i) {
                    let mut choice = self.free_space_choice_now(snap);
                    if choice.ticked.contains(&row.id) {
                        choice.ticked.retain(|id| id != &row.id);
                    } else {
                        choice.ticked.push(row.id.clone());
                    }
                    self.set_free_space_choice(snap, choice);
                }
            }
            Action::FreeSpaceToggleCaptures => {
                self.free_space_captures_open = !self.free_space_captures_open;
                self.dirty_takeover();
            }
            Action::FreeSpaceAge(days) => {
                let mut choice = self.free_space_choice_now(snap);
                choice.age_days = days;
                self.set_free_space_choice(snap, choice);
            }
            Action::FreeSpaceToggleCapture(i) => {
                if let Some(c) = snap.quick_clean.captures.get(i) {
                    self.backend.quick_clean(crate::parts::quick_clean::Ask::Keep { dir: c.dir.clone(), keep: !c.kept });
                }
            }
            Action::FreeSpaceClean => {
                // What the sheet showed: the rows that free now, the ages judged at the moment it drew them (review C1, C6).
                let choice = self.free_space_choice_now(snap);
                self.backend.quick_clean(snap.quick_clean.request(&choice, self.facts.free_space.now_day_secs));
            }
            Action::FreeSpaceMovePick(i) => {
                if i < snap.settings.picture_folders.len() {
                    self.free_space_move_choice = Some(i);
                    self.dirty_takeover();
                }
            }
            Action::FreeSpaceMoveGo => {
                let idx = self.free_space_move_choice.filter(|i| *i < snap.settings.picture_folders.len())
                    .or_else(|| (!snap.settings.picture_folders.is_empty()).then_some(0));
                if let Some(dest) = idx.and_then(|i| snap.settings.picture_folders.get(i)).cloned() {
                    self.backend.move_pictures(snap.picture_move.source.clone(), dest);
                }
            }
            Action::StatusPage => self.open_in_browser(crate::controller::vrchat_service::PAGE),
            Action::StatusRetry => self.backend.vrchat_status(true),
            Action::FootprintView(view) => {
                if self.footprint_view != view {
                    self.footprint_view = view;
                    self.dirty_takeover();
                }
            }
            // One press, the feature its row's reason names off (batch 1213): the same settings as its own switch.
            Action::FootprintOff(off) => {
                if let Some(patch) = off.patch() {
                    self.backend.patch_settings(patch);
                }
                if let Some(command) = off.command() {
                    self.backend.n4n0(command);
                }
            }
            Action::Pictures => {
                self.social_picking = false;
                self.open_sheet(Sheet::Pictures, panels::MEDIA, snap);
            }
            // Picking a picture for Social's message: the picture pressed goes on the message, and Social comes back.
            // Uses the same shared `invite_picture::can_send_item` rule that filtered the picker before showing.
            Action::Capture(n) if self.social_picking && self.recents.set.is_none() => {
                let rule = self.social_pick_rule(snap);
                self.social_picking = false;
                let picked = self.recents.tile(n).and_then(|recent| {
                    use crate::controller::invite_picture::{can_send_item, ItemKind};
                    match &recent.source {
                        crate::worlds::Picture::Shot { path, .. }
                            if !recent.session && can_send_item(rule.send, rule.vrchat_plus, rule.friend_has_orbiters, ItemKind::FlatPhoto(path)).is_ok() =>
                        {
                            Some((path.clone(), recent.title.clone(), recent.image.clone()))
                        }
                        _ => None,
                    }
                });
                match picked {
                    Some((path, title, image)) => {
                        self.social_thumb = image.map(|i| (format!("attached {}", path.display()), i)); // i18n: not shown (a key of the picture cache)
                        self.social.attached = Some((path, title));
                    }
                    None => {
                        if let Some(to) = self.social_person(snap) {
                            let why = crate::controller::invite_picture::can_send_item(
                                rule.send,
                                rule.vrchat_plus,
                                rule.friend_has_orbiters,
                                crate::controller::invite_picture::ItemKind::Capture3d,
                            )
                            .err()
                            .map(crate::controller::invite_picture::denied_text)
                            .unwrap_or_else(|| orbiters_i18n::tr("Only a picture can go with an invite: choose one of your pictures."));
                            self.social.said = Some((to, false, why.to_string(), Instant::now()));
                        }
                    }
                }
                self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
                // Back where the picture was asked for: the picker is not a step on the way back.
                if matches!(self.trail.last(), Some(Action::SocialOpen(_) | Action::Social)) {
                    self.trail.pop();
                }
                self.navigated = true;
            }
            Action::Capture(n) => {
                // A tile standing for several captures of one place opens to them; Back shows the whole gallery again.
                if self.recents.set.is_none() && self.facts.recent.get(n).is_some_and(|t| t.count > 1) {
                    if let Some(title) = self.recents.tile(n).map(|recent| recent.title.clone()) {
                        self.facts.gallery_set = Some(shown_title(&title));
                        self.recents.set_members = self.recents.loaded.iter().filter(|l| l.at == Some(n)).map(|l| l.key.clone()).collect();
                        self.recents.set = Some(title);
                        self.facts.gallery_scroll = 0.0;
                        self.gallery_to = 0.0;
                        self.throw = 0.0;
                        self.gallery_dirty();
                    }
                    return;
                }
                let Some(recent) = self.recents.tile(n) else { return };
                match recent.kind() {
                    panels::RecentKind::Capture if self.worlds_here && !self.facts.desktop => {
                        self.local_asked.push(crate::overlay::worlds::Relayed::ShowLocal { dir: recent.key.clone(), name: shown_title(&recent.title), changed: recent.modified });
                    }
                    // On a screen, one being made (or in line to be) opens on the sheet: how far it is, then its 3D in its place (batch 1222).
                    panels::RecentKind::NoView if self.facts.desktop && making_3d(&recent.key, snap).is_some() => self.open_tile(n, snap),
                    // Its caption says why not.
                    panels::RecentKind::NoView => out.clicked = false,
                    // A deferred press must not start sound after the menu went away.
                    panels::RecentKind::Video => {
                        if self.open.is_some() && self.facts.sheet == Some(Sheet::Pictures) && !self.hidden {
                            self.open_tile(n, snap);
                        }
                    }
                    // Nothing shows around the person with no headset: seen here first, as a picture is, with the app's window as what is next.
                    panels::RecentKind::Capture | panels::RecentKind::Picture => {
                        self.open_tile(n, snap);
                    }
                }
            }
            // A 3D picture's buttons on its tile (batch 1201 B): around the person or small, as the 3D worlds' page asks (the way first,
            // then the capture); Share to … on N4N0's History on the sheet; Hide.
            Action::Tile(n, panels::TileAct::Make(make)) => {
                let Some(recent) = self.recents.tile(n).filter(|r| r.session && !self.facts.desktop) else { return };
                let dir = recent.key.clone();
                self.make_3d(dir, make, snap);
            }
            Action::Tile(n, act) => {
                let Some(recent) = self.recents.tile(n).filter(|r| r.kind() == panels::RecentKind::Capture && self.worlds_here && !self.facts.desktop) else { return };
                let (key, name, changed) = (recent.key.clone(), shown_title(&recent.title), recent.modified);
                let showing = panels::tile_showing(&self.facts, n);
                match act {
                    panels::TileAct::Around | panels::TileAct::Small => {
                        let small = act == panels::TileAct::Small;
                        self.local_asked.push(crate::overlay::worlds::Relayed::View(crate::overlay::worlds::panel::Action::Small(small)));
                        if !showing {
                            self.local_asked.push(crate::overlay::worlds::Relayed::ShowLocal { dir: key, name, changed });
                        }
                    }
                    panels::TileAct::Share => self.share_capture(&key, snap),
                    panels::TileAct::Hide if showing => {
                        if let Some(worlds) = self.stage.worlds.as_mut() {
                            worlds.hide_view();
                        }
                    }
                    // (A recording's own, above.)
                    panels::TileAct::Hide | panels::TileAct::Make(_) => out.clicked = false,
                }
            }
            Action::Filter(filter) => {
                if self.facts.gallery_filter != filter {
                    self.facts.gallery_filter = filter;
                    self.facts.gallery_scroll = 0.0;
                    self.gallery_to = 0.0;
                    self.throw = 0.0;
                    self.gallery_dirty();
                }
            }
            Action::FullView => {
                self.facts.view_full = !self.facts.view_full;
                self.gallery_dirty();
            }
            Action::ClipToggle => {
                if let Some(clip) = &self.clip { clip.toggle(); }
            }
            Action::ClipSeek | Action::ClipVolume => {}
            Action::PictureBack => {
                self.stop_clip();
                self.facts.opened = None;
                self.facts.view_full = false;
                self.recents.big = None;
                self.gallery_dirty();
            }
            Action::PictureStep(after) => {
                if let Some(n) = self.facts.opened.and_then(|n| panels::picture_beside(&self.facts, n, after)) {
                    self.open_tile(n, snap);
                }
            }
            // It says why not, under the pointer.
            Action::Picture(_) if self.facts.no_kit => out.clicked = false,
            Action::Picture(mode) => {
                self.facts.picture_mode = Some(mode);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
                let host = &mut self.stage.host;
                // The length the tiles show, even one chosen a moment ago that the settings do not have yet.
                host.menu.photo_length = orbiters_n4n0::menu::photo_length(self.facts.length);
                let mut effects = host.press(Target::TakeOf(mode));
                // On the desktop the camera cannot be open under these menus, so the picture is asked for and waits for it.
                let mut waits = None;
                if self.facts.desktop {
                    for effect in &mut effects {
                        if let Effect::Photo3d { timer, length, mode } = *effect {
                            waits = Some(timer);
                            *effect = Effect::PhotoChoice { timer, length, mode };
                        }
                    }
                }
                host.effects(effects, snap, &self.backend);
                if let Some(seconds) = waits {
                    self.backend.n4n0(crate::ipc::N4n0Command::Photo3DWhenCamera { seconds });
                }
            }
            // Off, 3, 5, 10 s, then off again: the timer of N4N0's menu and of every 3D picture's button, kept (Enzo 2026-12-03).
            Action::PictureTimer => {
                let host = &mut self.stage.host;
                let next = (TIMERS.iter().position(|t| *t == host.menu.photo_timer).unwrap_or(0) + 1) % TIMERS.len();
                let effects = host.press(Target::Timer(next as u8));
                host.effects(effects, snap, &self.backend);
                self.facts.timer = TIMERS[next];
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // The headset's cluster (batch 1206): a timer's chip sets that timer (the same one as every 3D picture's button, kept), and closes "…".
            Action::PictureTimerSet(seconds) => {
                let host = &mut self.stage.host;
                if let Some(at) = TIMERS.iter().position(|t| *t == seconds) {
                    let effects = host.press(Target::Timer(at as u8));
                    host.effects(effects, snap, &self.backend);
                    self.facts.timer = seconds;
                }
                self.camera_more = false;
                self.camera_dirty();
            }
            Action::PictureLengthSet(length) => {
                self.length_held = Some((length, Instant::now()));
                self.facts.length = length;
                let mut settings = snap.settings.clone();
                settings.photo_3d = length;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            Action::CameraMore => {
                self.camera_more = !self.camera_more;
                self.camera_dirty();
            }
            // Over the camera, or above a hand: kept in the settings, so that they open where they were left.
            Action::CameraToolsOn(on) => {
                self.camera_tools_held = Some((on, Instant::now()));
                self.facts.camera.tools_on = on;
                let mut settings = snap.settings.clone();
                settings.orbit.camera_tools_on = on;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            // 1, 4, 8 s, then 1 s again: the Capture page's setting, shown on both 3D tiles.
            Action::PictureLength => {
                let length = panels::next_length(self.facts.length);
                self.length_held = Some((length, Instant::now()));
                self.facts.length = length;
                let mut settings = snap.settings.clone();
                settings.photo_3d = length;
                self.backend.save_changes(&snap.settings, &settings);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // Beside VRChat's camera alone, whose picture it records (Enzo, F14 and F15): no other part has Record, and this one does nothing elsewhere.
            Action::Record => {
                self.camera_more = false;
                if self.camera_tools_up() && !self.facts.capture_busy {
                    self.backend.start_camera_recording();
                } else {
                    out.clicked = false;
                }
            }
            // Stop only, never a start: pressed again while it stops, nothing.
            Action::StopRecording => {
                let live = !snap.capture.photo_3d && matches!(snap.capture.state, CaptureState::Starting | CaptureState::Recording | CaptureState::Paused);
                if live && self.stop_asked.is_none_or(|at| at.elapsed() >= STOP_SAID_FOR) {
                    self.stop_asked = Some(Instant::now());
                    self.backend.stop_capture();
                    for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                        panel.dirty = true;
                    }
                } else {
                    out.clicked = false;
                }
            }
            // Measured by `vr.rs` on its next turn; a press while it measures does nothing.
            // The hand that pressed it takes the tools (`vr.rs`): nothing to do here.
            Action::CameraDrag => {}
            Action::CameraDismiss => self.dismiss_camera = true,
            Action::CameraReposition => {
                // Greyed until the avatar's pattern lands ([`camera_reposition::MEASURES`]): a press does nothing; pointed, it says why.
                if !camera_reposition::MEASURES || self.camera_reposition == Some(camera_reposition::Shown::Measuring) {
                    out.clicked = false;
                } else {
                    self.reposition_asked = true;
                }
            }
            // Back to what was measured for the avatar worn (`vr.rs`), the person's lining up forgotten; lining up ends.
            Action::CameraLineUpReset => {
                self.camera_line_up = panels::LineUp::Hidden;
                self.line_up_result = None;
                self.line_up_reset = true;
                self.camera_dirty();
            }
            // Lining the tools up with VRChat's camera by hand: begun, or Done (kept by `vr.rs` for the avatar worn).
            Action::CameraLineUp => {
                if self.camera_line_up == panels::LineUp::On {
                    self.camera_line_up = panels::LineUp::Hidden;
                    self.line_up_done = true;
                } else {
                    self.line_up_result = None;
                    self.camera_line_up = panels::LineUp::On;
                }
                self.camera_dirty();
            }
            // The camera's own scan: around the camera, no page (Enzo, F17).
            Action::CameraQr => {
                if self.facts.camera.qr_takes_a_picture() {
                    self.backend.camera_picture_take();
                } else {
                    self.backend.camera_qr(self.facts.camera.qr == panels::CameraQr::Off);
                }
                self.camera_dirty();
            }
            // The camera's Links button (batch 1215): one read on a press; pressed again while it reads or its links show, they go.
            Action::CameraLinks => {
                let shown = self.facts.camera.links.busy() || matches!(self.facts.camera.links, panels::CameraLinks::Found(_));
                self.backend.camera_links(!shown);
                self.camera_dirty();
            }
            Action::CameraLinksClose => {
                self.backend.camera_links(false);
                self.camera_dirty();
            }
            Action::CameraPictureKeep => {
                if let Some(picture) = self.facts.camera.picture {
                    self.backend.camera_picture_keep(picture.id);
                }
                self.camera_dirty();
            }
            // A link picked: the service opens it as a QR code's link (`Qr::Found`, which [`Panels::follow`] opens over the camera or in the browser).
            Action::CameraLinkOpen(i) => {
                if let Some(link) = panels::links_picker::links(&self.facts).get(i) {
                    self.backend.camera_link_open(link.url.clone());
                }
                self.camera_dirty();
            }
            // One video at a time: a press on the other one's button says so, and stops nothing.
            Action::CameraVideo | Action::CameraFirstPerson if snap.video_rec.state != crate::state::VideoRecState::Idle && snap.video_rec.first_person != (action == Action::CameraFirstPerson) => {
                let camera = panels::CameraNow { video_state: snap.video_rec.state, video_first_person: snap.video_rec.first_person, ..Default::default() };
                let why = camera.other_video(action == Action::CameraFirstPerson).unwrap_or_default();
                self.facts.note = Some((tr("Video not recorded").to_string(), why.to_string()));
                self.note.until = Some(Instant::now() + NOTE_FOR);
                self.camera_dirty();
            }
            Action::VideoMic => {
                let Some(mic) = snap.video_rec.microphone(snap.settings.video.microphone) else {
                    out.clicked = false;
                    return;
                };
                self.backend.patch_settings(mic.press());
                self.camera_dirty();
            }
            // Beside VRChat's camera (batch 1233), as the button above the pages.
            Action::CameraFirstPerson => {
                self.camera_framing_open = false;
                self.act(Action::RecordView, snap, out);
                self.camera_dirty();
            }
            // Quick MP4 video from VRChat's stream camera.
            Action::CameraVideo => {
                use crate::state::VideoRecState;
                match snap.video_rec.state {
                    VideoRecState::Idle => {
                        self.camera_framing_open = false;
                        self.video_asked = Some(Instant::now());
                        self.backend.start_video(!self.facts.desktop, self.facts.sheet == Some(Sheet::All));
                        self.camera_dirty();
                    }
                    VideoRecState::Starting | VideoRecState::Recording => {
                        self.backend.stop_video(snap.video_rec.session);
                        self.camera_dirty();
                    }
                    VideoRecState::Stopping => {
                        out.clicked = false;
                    }
                }
            }
            Action::CameraFraming => {
                self.camera_framing_open = !self.camera_framing_open;
                self.camera_dirty();
            }
            Action::FramingSet(guide) => {
                let mut settings = snap.settings.clone();
                settings.video.framing = guide;
                self.facts.camera.framing = guide;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            Action::FramingCropToggle => {
                let mut settings = snap.settings.clone();
                settings.video.crop_to_guide = !settings.video.crop_to_guide;
                self.facts.camera.crop_to_guide = settings.video.crop_to_guide;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            // Call while calls are not open to this account: the caption's note says why for a few seconds, nothing opens.
            Action::Page(Target::Call) if self.facts.calls_soon => {
                self.facts.note = Some((tr!("{tool} · Coming soon", tool = tr_ctx("voice call", "Call")), tr(panels::CALLS_SOON_WHY).to_string()));
                self.note.until = Some(Instant::now() + NOTE_FOR);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // Call in the conversation of a friend Orbiters cannot ring (greyed out): why, for a few seconds; nothing opens.
            Action::Page(Target::Call) if self.facts.sheet == Some(Sheet::Social) && self.facts.social.call_no.is_some() => {
                self.facts.note = Some((tr_ctx("voice call", "Call").to_string(), self.facts.social.call_no.clone().unwrap_or_default()));
                self.note.until = Some(Instant::now() + NOTE_FOR);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            Action::Page(target) => self.open_page(target, snap),
            // A previous instance's world: its page on the 3D worlds sheet (F10). Nothing is sent to VRChat: only the chips invite.
            Action::WorldInfo(_) | Action::SocialWorld(..) => {
                let (id, name) = match action {
                    Action::WorldInfo(group) => {
                        let Some(visit) = self.action_facts().worlds_visited.get(group) else { return };
                        (visit.world_id.clone(), visit.name.clone())
                    }
                    Action::SocialWorld(key, world) => {
                        let Some(place) = panels::social_sheet::world_of(snap, &self.social, key, world) else { return };
                        (place.world_id.clone(), place.world_name.clone())
                    }
                    _ => unreachable!(),
                };
                if !self.worlds_here {
                    return;
                }
                self.open_world_sheet(&id, &name, false, snap);
            }
            // A world's star (batch 1129 D): put in the first VRChat favorite list with room, or taken out; what it did is said on the sheet.
            // Its list of the person's favorite lists to choose from, or, in one already, the way out (batch 1206): the star itself changes nothing.
            // Pressed again, the list goes.
            Action::Favorite(group) => {
                let Some(visit) = self.action_facts().worlds_visited.get(group).cloned() else { return };
                match visit.star {
                    panels::VisitStar::Off | panels::VisitStar::On(_) if self.favorite_choice.as_deref() == Some(visit.world_id.as_str()) => self.favorite_choice = None,
                    // No list to choose from: what VRChat says of it, as before.
                    panels::VisitStar::Off if snap.world_favorites.groups.is_empty() => self.backend.world_favorite(snap.world_favorites.user.as_deref().unwrap_or_default(), &visit.world_id, None, true),
                    panels::VisitStar::Off | panels::VisitStar::On(_) => {
                        self.favorite_choice = Some(visit.world_id.clone());
                        self.favorite_account = snap.world_favorites.user.clone().unwrap_or_default();
                    }
                    _ => {}
                }
                self.dirty_takeover();
            }
            Action::FavoriteList(n) => {
                let Some(world) = self.favorite_choice.clone() else { return };
                let Some((tag, _)) = snap.world_favorites.groups.get(n).cloned() else { return };
                // A full one says so where it is pointed at; pressed, it does nothing and the list stays.
                if snap.world_favorites.held(&tag) >= orbiters_core::vrchat_api::WORLD_GROUP_MOST {
                    out.clicked = false;
                    return;
                }
                self.favorite_choice = None;
                self.backend.world_favorite(&self.favorite_account, &world, Some(&tag), true);
                self.dirty_takeover();
            }
            Action::FavoriteRemove => {
                let Some(world) = self.favorite_choice.take() else { return };
                self.backend.world_favorite(&self.favorite_account, &world, None, false);
                self.dirty_takeover();
            }
            Action::FavoriteAway => {
                self.favorite_choice = None;
                self.dirty_takeover();
            }
            Action::Invite(group, visit) => {
                let asked = self.action_facts().worlds_visited.get(group).and_then(|w| {
                    let location = if visit == 0 { Some(w.location.clone()) } else { w.earlier.get(visit - 1).map(|e| e.0.clone()) };
                    location.map(|l| (l, w.name.clone()))
                });
                if let Some((location, name)) = asked {
                    let host = &mut self.stage.host;
                    let effects = host.menu.invite_to(location.clone(), &name);
                    // Only a send the menu took is the chip's (A04: one refused while another waits keeps the first's).
                    if !effects.is_empty() {
                        self.invited = Some((location, Instant::now()));
                    }
                    host.effects(effects, snap, &self.backend);
                }
            }
            Action::Volume(up) => {
                let host = &mut self.stage.host;
                let effects = host.press(if up { Target::VolumeUp } else { Target::VolumeDown });
                host.effects(effects, snap, &self.backend);
            }
            Action::Mute => {
                let host = &mut self.stage.host;
                let effects = host.press(Target::Mute);
                host.effects(effects, snap, &self.backend);
            }
            Action::FastWalk => {
                // One press is one change: a press counted twice (a laser's click and its echo, a double trigger) within
                // [`FAST_WALK_AGAIN`] would turn it back (batch 1203: Fast walk left on after a press meant to turn it off).
                if self.fast_walk_pressed.is_some_and(|at| at.elapsed() < FAST_WALK_AGAIN) {
                    return;
                }
                self.fast_walk_pressed = Some(Instant::now());
                let host = &mut self.stage.host;
                host.follow(snap);
                let effects = host.press(Target::FastWalk);
                host.effects(effects, snap, &self.backend);
            }
            Action::PlayPause | Action::Previous | Action::Next => {
                let target = match action {
                    Action::Previous => Target::MediaPrevious,
                    Action::Next => Target::MediaNext,
                    _ => Target::MediaPlayPause,
                };
                let host = &mut self.stage.host;
                let effects = host.press(target);
                host.effects(effects, snap, &self.backend);
            }
            Action::Timeline | Action::VolumeBar => {}
            // Ask N4N0 (its tab, the quick menu's row): N4N0's conversation in Social, the one place to talk to it (batch 1202).
            Action::Talk => {
                if self.facts.n4n0 {
                    self.ask_asked = true;
                    self.social_pick(panels::SocialKey::N4n0, snap);
                    self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
                }
            }
            Action::AssistantSwitch => {
                let on = self.facts.assistant_off;
                self.switch_assistant(on);
            }
            Action::TalkToggle => match self.facts.talk {
                panels::TalkNow::Off(_) => {}
                panels::TalkNow::AssistantOff => self.switch_assistant(true),
                // Signed out of Orbiters: the way to sign in, at once (F23).
                panels::TalkNow::SignIn => self.backend.sign_in(),
                panels::TalkNow::Failed => self.backend.n4n0(N4n0Command::AskRetry),
                // The person's own press: by the button from now on, for this visit of the page (F24).
                _ => {
                    let down = snap.n4n0.voice.automatic || !snap.n4n0.listening;
                    self.talking = down;
                    let stamp = self.ask_stamp().filter(|_| down);
                    // Let go: the press on the picture that was pressed (verify4-r21 P9).
                    let press = if down { None } else { self.action_facts().talk_press };
                    self.ask_press = stamp.map(|s| s.seq);
                    self.backend.n4n0(N4n0Command::AskTalk { down, stamp, press });
                }
            },
            // The conversation on the picture that was pressed, never one begun since.
            Action::NewConversation => {
                let conversation = Some(self.action_facts().talk_conversation);
                let stamp = self.ask_stamp();
                self.backend.n4n0(N4n0Command::NewConversation { conversation, stamp });
            }
            // The question's Yes or No, as saying it (REQUEST20 6).
            // For the question on the picture that was pressed, never the one that came since (verify2-r21 B1).
            Action::AskAnswer(yes) => {
                if let Some(stamp) = self.ask_stamp().filter(|s| s.question.is_some()) {
                    self.backend.n4n0(N4n0Command::AskAnswer { yes, stamp: Some(stamp) });
                }
            }
            // The failed message of the button as it was drawn: a late press of an older one is refused by its number.
            Action::RetryTurn => {
                if let Some((id, _, true)) = self.action_facts().talk_retry {
                    let stamp = self.ask_stamp();
                    self.backend.n4n0(N4n0Command::RetryTurn { id, stamp });
                }
            }
            // A card's button under an answer (batch 1129 I): the press goes by the path the overlay (or Home) has for that thing.
            Action::TalkCard(i, j) => {
                use orbiters_n4n0::cited::Cited;
                let facts = self.action_facts();
                let Some(cited) = facts.talk_refs.get(i).and_then(|r| r.get(j)).cloned() else { return };
                if !panels::talk_card_act(&cited, &facts).is_some_and(|(_, _, can)| can) {
                    return;
                }
                match cited {
                    // Its page on the 3D worlds sheet, where Go there lists its instances (as a previous instance's world opens).
                    Cited::World { id, name, .. } => {
                        self.open_world_sheet(&id, &name, false, snap);
                    }
                    // An invite to it, as a previous instance's chip sends one.
                    Cited::Instance { location, world } => {
                        let host = &mut self.stage.host;
                        let effects = host.menu.invite_to(location.clone(), &world);
                        // Only a send the menu took is the card's (A04).
                        if !effects.is_empty() {
                            self.invited = Some((location, Instant::now()));
                        }
                        host.effects(effects, snap, &self.backend);
                    }
                    // Their profile over Home in the window, for the account on show (as the assistant opens it).
                    Cited::User { id, .. } => {
                        if let Some(me) = facts.talk_account.clone() {
                            let action = orbiters_core::launcher::Action::As { account: me, action: Box::new(orbiters_core::launcher::Action::OpenProfile { id }) };
                            if self.backend.launcher(action) {
                                self.backend.show_page("page:Home");
                            }
                        }
                    }
                    Cited::Avatar { id, .. } => {
                        if let Some(me) = facts.talk_account.clone() {
                            self.backend.wear_avatar(me, id);
                        }
                    }
                    _ => {}
                }
            }
            Action::TalkActions => {
                self.facts.talk_actions = !self.facts.talk_actions;
                self.facts.gallery_scroll = 0.0;
                self.gallery_to = 0.0;
                self.throw = 0.0;
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
            Action::Peek => {
                self.set_hidden(!self.hidden);
            }
            Action::SmallView(on) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.view_small(on);
                }
            }
            Action::HideView => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.hide_view();
                }
            }
            Action::ScrollBar => {}
            // Play on hand player (batch 1214), on a result or a History row.
            Action::VideoPlay(i) => {
                if let Some(video) = self.action_facts().videos.get(i).cloned() {
                    self.play_on_hand_player(snap, &video.id, &video.title);
                }
            }
            Action::HistoryPlay(i) => {
                let shown = self.action_facts().history.rows.iter().find(|r| r.index == i).map(|r| r.url.clone());
                let Some((link, title, _)) = self.history.video(i, shown.as_deref()) else { return };
                if let Some(id) = orbiters_core::video_history::youtube_id(&link) {
                    self.play_on_hand_player(snap, &id, &title);
                }
            }
            Action::VideoDrop(_) if !self.stage.host.menu.can_drop => self.drop_refused(snap),
            Action::VideoDrop(_) if self.drop_blocked(snap) => {}
            Action::Video(i) | Action::VideoDrop(i) => {
                // The row pressed, gone from the results before it was acted on (a refresh): a Drop says so rather than end in silence (CT6). Looked up by
                // its id, never by its place, where another video may stand now.
                let found = self.action_facts().videos.get(i).map(|v| v.id.clone()).and_then(|id| Some((self.stage.host.menu.results.iter().position(|v| v.id == id)?, id)));
                let Some((i, id)) = found else {
                    if matches!(action, Action::VideoDrop(_)) {
                        self.drop_sent = None;
                        self.drop_said(tr("No card came out"), tr("This video is no longer in the list. Search again."));
                    }
                    return;
                };
                // Drop in world is beside Copy link on every row: it drops in one press. N4N0's menu drops only the row copied before (on the avatar's screen
                // Drop shows once copied), so pressed first here it did nothing at all (batch 1213, Enzo: "nothing happened"). As All tools' Drop link does.
                if matches!(action, Action::VideoDrop(_)) {
                    self.stage.host.menu.copied = Some(id.clone());
                }

                if matches!(action, Action::Video(_)) {
                    self.copied = Some((i, Instant::now()));
                }
                // The menu's page of results is what its rows press on.
                let host = &mut self.stage.host;
                host.menu.result_page = i / orbiters_n4n0_core::menu::RESULTS_PER_PAGE;
                let row = (i % orbiters_n4n0_core::menu::RESULTS_PER_PAGE) as u8;
                let effects = host.press(if matches!(action, Action::Video(_)) { Target::Copy(row) } else { Target::Drop(row) });
                let dropped = effects.iter().find_map(|e| if let Effect::Drop { link, .. } = e { Some(link.clone()) } else { None });
                host.effects(effects, snap, &self.backend);
                if let Some(link) = dropped {
                    self.drop_asked(link, snap);
                } else if matches!(action, Action::VideoDrop(_)) {
                    self.drop_said(tr("No card came out"), tr("This video is no longer in the list. Search again."));
                }
            }
            Action::ResultsBack => {
                let host = &mut self.stage.host;
                let effects = host.press(Target::Back);
                host.effects(effects, snap, &self.backend);
            }
            Action::KeepPoseToggle => {
                let next = !self.keep_pose_now(snap);
                self.switch_keep_pose(next);
            }
            // YouTube's History (REQUEST19 2): its page from YouTube's; pressed there again, back to YouTube.
            Action::VideoHistory if self.facts.sheet == Some(Sheet::VideoHistory) => self.go_back(snap, out),
            Action::VideoHistory => {
                self.open_sheet(Sheet::VideoHistory, panels::history_sheet::TITLE, snap);
                self.history.look_now();
                self.history_asked = None;
            }
            // A video of History, as a result of YouTube's: its link to the clipboard (for the world's player), or a card of it in
            // the world, through N4N0's menu's own effects; said as the menu says them.
            Action::HistoryCopy(i) => {
                let shown = self.action_facts().history.rows.iter().find(|r| r.index == i).map(|r| r.url.clone());
                let Some((link, title, _)) = self.history.video(i, shown.as_deref()) else { return };
                self.history_copied = Some((i, Instant::now()));
                let host = &mut self.stage.host;
                let said = if host.menu.can_drop { mark("Link copied: paste it, or Drop it") } else { mark("Link copied: paste it in the video player") };
                host.menu.notice = Some(said.into());
                host.effects(vec![Effect::Copy { link, title }], snap, &self.backend);
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
            // Greyed where the avatar cannot drop a card: its caption says why, and nothing is sent.
            Action::HistoryDrop(_) if !self.stage.host.menu.can_drop => self.drop_refused(snap),
            Action::HistoryDrop(_) if self.drop_blocked(snap) => {}
            Action::HistoryDrop(i) => {
                let shown = self.action_facts().history.rows.iter().find(|r| r.index == i).map(|r| r.url.clone());
                let Some((link, title, video)) = self.history.video(i, shown.as_deref()) else {
                    // Gone from History since it was shown: said, nothing dropped (CT6).
                    self.drop_sent = None;
                    self.drop_said(tr("No card came out"), tr("This video is no longer in History."));
                    return;
                };
                let host = &mut self.stage.host;
                host.menu.notice = Some(mark("Dropped: grab the card to copy its link").into());
                host.effects(vec![Effect::Drop { link: link.clone(), title, video }], snap, &self.backend);
                self.drop_asked(link, snap);
            }
            // Orbiters' window on Unity projects, its dialog that adds N4N0 open on the avatar worn (or asking which), and said here: in a
            // headset the window is not in sight (batch 1209).
            Action::AddKit => {
                self.backend.show_page(&crate::backend::add_n4n0_page(snap.n4n0.avatar_id.as_deref()));
                self.facts.note = Some((tr(panels::OPENED_ON_DESKTOP).to_string(), tr(panels::OPENED_ON_DESKTOP_WHY).to_string()));
                self.note.until = Some(Instant::now() + NOTE_FOR);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // The window, at Settings, VRChat account (REQUEST20 4).
            Action::ConnectVrchat => self.backend.show_page("vrchat-account"),
            Action::SeeInApp => {
                if let Some(loaded) = self.facts.opened.and_then(|n| self.recents.tile(n)) {
                    self.backend.show_page(&format!("session:{}", loaded.key.display())); // i18n: not shown (a page's name for the app)
                }
            }
            Action::ShareOpened => {
                if let Some(key) = self.facts.opened.and_then(|n| self.recents.tile(n)).map(|loaded| loaded.key.clone()) {
                    self.share_capture(&key, snap);
                }
            }
            Action::AvatarGun => {
                self.open_sheet(Sheet::AvatarGun, panels::avatar_gun_sheet::TITLE, snap);
                // Its lists read again (VRChat's answers are kept a minute by the service).
                self.gun_store.again();
            }
            Action::AvatarGunRetry => self.gun_store.again(),
            Action::PublicAvatars => {
                self.avatars_typing = false;
                self.open_sheet(Sheet::PublicAvatars, crate::public_avatars::TITLE, snap);
            }
            Action::PublicAvatarPick(i) => {
                if self.avatars_typing {
                    self.avatars_typing = false;
                    self.report_menu();
                }
                let id = self.action_facts().public_avatars.tiles.get(i).map(|t| t.avatar.id.clone());
                if let Some(id) = id {
                    self.avatars.select(&id, Some(&self.backend), snap);
                    self.dirty_takeover();
                }
            }
            Action::PublicAvatarMore(kind) => {
                self.avatars.more(kind, Some(&self.backend), snap);
                self.dirty_takeover();
            }
            Action::PublicAvatarRetry => {
                self.avatars.again();
                self.dirty_takeover();
            }
            Action::PublicAvatarField => {
                if self.facts.no_page_keys() {
                    self.avatars_typing = true;
                } else {
                    self.avatars_typing = !self.avatars_typing;
                }
                if self.avatars_typing {
                    self.avatars_cursor.to_end();
                    self.avatars_keys_seen = snap.n4n0.keys.last().map(|(n, _)| *n).or(Some(0));
                } else {
                    self.avatars.search_now();
                }
                self.report_menu();
                self.dirty_takeover();
            }
            Action::PublicAvatarKey(c) => {
                let mut query = self.avatars.query().to_string();
                let _ = self.avatars_cursor.apply(&mut query, orbiters_core::avatar_search::QUERY_MAX, true, &orbiters_n4n0_core::menu::KeyInput::Text(c.to_string()), || None, |_| {});
                self.avatars.set_query(&query);
                self.dirty_takeover();
            }
            Action::PublicAvatarClear => {
                self.avatars.set_query("");
                self.avatars_cursor.to_end();
                self.dirty_takeover();
            }
            Action::PublicAvatarBackspace | Action::SocialBackspace | Action::ProblemBackspace => self.erase_typed(&orbiters_n4n0_core::menu::KeyInput::Backspace),
            Action::PublicAvatarDone => {
                self.avatars_typing = false;
                self.avatars.search_now();
                self.report_menu();
                self.avatars_to_top();
            }
            Action::PublicAvatarPlatform => {
                self.avatars_typing = false;
                self.report_menu();
                let next = panels::public_avatars_sheet::next_platform(panels::public_avatars_sheet::single(self.avatars.filters.platforms));
                self.avatars.filters.platforms = panels::public_avatars_sheet::only(next);
                self.avatars_to_top();
            }
            Action::PublicAvatarWithin => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.filters.updated_within = panels::public_avatars_sheet::next_within(self.avatars.filters.updated_within);
                self.avatars_to_top();
            }
            Action::PublicAvatarSort => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.filters.sort = panels::public_avatars_sheet::next_sort(self.avatars.filters.sort);
                self.avatars_to_top();
            }
            Action::PublicAvatarMaker => {
                self.avatars_typing = false;
                self.report_menu();
                let maker = self.action_facts().public_avatars.selected.as_ref().map(|(a, _, _)| orbiters_core::avatar_search::Author { id: a.author_id.clone(), name: a.author.clone() });
                if let Some(maker) = maker.filter(|m| !m.name.is_empty()) {
                    self.avatars.set_author(Some(maker));
                    self.avatars_to_top();
                }
            }
            Action::PublicAvatarMakerClear => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.set_author(None);
                self.avatars_to_top();
            }
            Action::PublicAvatarRank => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.filters.at_least = panels::public_avatars_sheet::next_rank(self.avatars.filters.at_least);
                self.avatars_to_top();
            }
            Action::PublicAvatarEquip => {
                let picked = self.action_facts().public_avatars.selected.as_ref().map(|(a, _, _)| (a.id.clone(), a.name.clone()));
                let view = self.action_facts().public_avatars.equip.clone().filter(|v| v.enabled);
                match (picked, view.map(|v| v.press)) {
                    // Signed out: the button says it signs in, and does (batch 1216 [14]).
                    (_, Some(crate::public_avatars::EquipPress::SignIn)) => self.backend.show_page("vrchat-account"),
                    (Some((id, name)), Some(crate::public_avatars::EquipPress::Equip)) => self.backend.public_avatars(crate::controller::public_avatars::Command::Equip { id, name }),
                    _ => {}
                }
            }
            Action::PublicAvatarFavorites | Action::PublicAvatarFavoritePage(_) | Action::PublicAvatarFavorite(_) | Action::PublicAvatarFavoritesRefresh => {
                let shown = &self.action_facts().public_avatars;
                let Some((avatar, _, _)) = &shown.selected else { return };
                if shown.scope.as_ref() != Some(&crate::controller::vrchat_data::Scope::of(snap)) || self.avatars.selected_id() != Some(avatar.id.as_str()) {
                    return;
                }
                match action {
                    Action::PublicAvatarFavoritesRefresh if !shown.favorite_reading => {
                        self.backend.public_avatars(crate::ipc::PublicAvatarsCommand::FavoritesRead { force: true });
                    }
                    Action::PublicAvatarFavorites if shown.favorite.as_ref().is_some_and(|f| f.1) => {
                        self.avatar_favorite_page = shown.favorite_page.is_none().then(|| (avatar.id.clone(), 0));
                        self.avatars_typing = false;
                    }
                    Action::PublicAvatarFavoritePage(next) => {
                        if let Some(page) = shown.favorite_page {
                            self.avatar_favorite_page = Some((avatar.id.clone(), if next { page.saturating_add(1) } else { page.saturating_sub(1) }));
                        }
                    }
                    Action::PublicAvatarFavorite(i) if shown.favorite_page.is_some() => {
                        if let Some(command) = shown.favorite_rows.get(i).and_then(|row| row.command(snap.public_avatars.favorites.user.as_deref(), avatar)) {
                            self.backend.public_avatars(command);
                            self.avatar_favorite_page = None;
                        }
                    }
                    _ => {}
                }
                self.dirty_takeover();
            }
            Action::PublicAvatarUndo => self.backend.public_avatars(crate::controller::public_avatars::Command::Undo),
            // Social (batch 1201 D).
            Action::Social => self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap),
            Action::SocialOpen(key) => {
                self.social_pick(key, snap);
                self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
            }
            Action::SocialPick(key) => {
                // N4N0 chosen among the conversations: the person asks to talk to it.
                self.ask_asked = key == panels::SocialKey::N4n0;
                self.social_pick(key, snap);
                self.ask_asked = false;
            }
            Action::SocialWith(invite) => self.social.with_invite = invite,
            Action::SocialInstances(on) => {
                self.social.instances = on;
                if on {
                    self.social.heatmap_expanded = false;
                    self.social.heatmap_hover = None;
                }
                if let (true, Some(id)) = (on, self.social_person(snap)) {
                    self.backend.social(crate::controller::social::Command::History { person: id });
                }
            }
            Action::SocialHeatmapToggle => {
                self.social.heatmap_expanded = !self.social.heatmap_expanded;
                self.social.heatmap_hover = None;
                if self.social.heatmap_expanded {
                    self.social.instances = false;
                    if let Some(id) = self.social_person(snap) {
                        let period = self.social.heatmap_period;
                        if snap.social.overlay_period(&id, period).is_none() {
                            self.backend.social(crate::controller::social::Command::Presence {
                                surface: crate::ipc::PresenceSurface::Overlay,
                                person: id,
                                period,
                            });
                        }
                    }
                    self.social.scroll_on = panels::social_sheet::SocialList::Talk;
                    self.social.talk_from_end = f32::MAX;
                    (self.facts.gallery_scroll, self.gallery_to) = (0.0, 0.0);
                    self.social_to_end = false;
                } else {
                    self.social_to_end = true;
                }
                self.dirty_takeover();
            }
            Action::SocialHeatmapPeriod(period) => {
                if self.social.heatmap_period != period {
                    // What shows now holds its place while the new period is read.
                    self.social.heatmap_held = self.facts.social.heatmap.clone().filter(|h| h.session_count > 0);
                    self.social.heatmap_period = period;
                    self.social.heatmap_hover = None;
                    if let Some(id) = self.social_person(snap).filter(|id| snap.social.overlay_period(id, period).is_none_or(|h| h.loading)) {
                        self.backend.social(crate::controller::social::Command::Presence {
                            surface: crate::ipc::PresenceSurface::Overlay,
                            person: id,
                            period,
                        });
                    }
                    self.dirty_takeover();
                }
            }
            Action::SocialBoop | Action::SocialInvite | Action::SocialRequest => {
                if let Some(to) = self.social_person(snap) {
                    let action = match action {
                        Action::SocialBoop => orbiters_core::launcher::Action::Boop { to: to.clone(), emoji: None },
                        Action::SocialInvite => orbiters_core::launcher::Action::Invite { to: to.clone(), message: None },
                        _ => orbiters_core::launcher::Action::RequestInvite { to: to.clone() },
                    };
                    self.social_send(snap, to, action);
                }
            }
            Action::SocialPlayIntentSet => {
                if let Some(to) = self.social_person(snap) {
                    self.backend.social(crate::controller::social::Command::PlayIntentSet { to, epoch: snap.n4n0.account_epoch });
                }
            }
            Action::SocialPlayIntentStop => {
                if let Some(to) = self.social_person(snap) {
                    self.backend.social(crate::controller::social::Command::PlayIntentStop { to, epoch: snap.n4n0.account_epoch });
                }
            }
            Action::SocialPlayIntentDismiss(key) => {
                if let Some(from) = panels::social_sheet::person_of(snap, key) {
                    self.backend.social(crate::controller::social::Command::PlayIntentDismiss { from, epoch: snap.n4n0.account_epoch });
                }
            }
            // The field (batch 1202: no Write page any more): typing starts on this very screen, with the computer's keyboard (the service
            // hands its keys over while it is said to type) and, in a headset, the page's own keys. From the quick menu's row it opens Social.
            Action::SocialWrite => {
                if self.facts.sheet != Some(Sheet::Social) {
                    self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
                }
                self.social.typing = true;
                self.social.finding = false;
                self.social.draft_cursor.to_end();
                self.social_keys_seen = snap.n4n0.keys.last().map(|(n, _)| *n).or(Some(0));
                self.report_menu();
                self.dirty_takeover();
            }
            // The search over the people (batch 1202 round 5): the keys type in it, the computer's on the desktop and the page's in a headset,
            // until a person is opened, Esc, the keys put away or the composer's field pressed.
            Action::SocialFind => {
                self.social.typing = true;
                self.social.finding = true;
                self.social.search_cursor.to_end();
                (self.social.selected, self.social.report) = (None, None);
                self.social_keys_seen = snap.n4n0.keys.last().map(|(n, _)| *n).or(Some(0));
                self.report_menu();
                self.dirty_takeover();
            }
            Action::SocialWithN4n0 => {
                // Kept in the settings: the list opens as it was left.
                let on = !panels::social_sheet::only_with_n4n0(snap, &self.social);
                self.social.with_n4n0 = Some(on);
                let mut settings = snap.settings.clone();
                settings.orbit.friends_with_n4n0 = on;
                self.backend.save_changes(&snap.settings, &settings);
                self.social_list_to_top();
                self.dirty_takeover();
            }
            Action::SocialFindClear => {
                self.social.search.clear();
                self.social.search_cursor.to_end();
                self.social_list_to_top();
                self.dirty_takeover();
            }
            Action::SocialType(c) if self.social.finding => {
                let _ = self.social.search_cursor.apply(&mut self.social.search, panels::social_sheet::MESSAGE_MOST, true, &orbiters_n4n0_core::menu::KeyInput::Text(c.to_string()), || None, |_| {});
                self.social_list_to_top();
                self.dirty_takeover();
            }
            Action::SocialType(c) => {
                let most = panels::social_sheet::most_typed(&self.action_facts().social);
                let typed = panels::social_sheet::typed(&self.social.draft, c);
                let _ = self.social.draft_cursor.apply(&mut self.social.draft, most, true, &orbiters_n4n0_core::menu::KeyInput::Text(typed), || None, |_| {});
                self.dirty_takeover();
            }
            Action::SocialKeysAway => {
                self.social.typing = false;
                self.report_menu();
                self.dirty_takeover();
            }
            Action::SocialSend => self.social_send_draft(snap),
            // Listening for the field: N4N0 writes what it heard there (its dictation, as N4N0's menu's search has it).
            Action::SocialMic => {
                if self.social.dictating.take().is_none() {
                    self.social.dictating = Some(Instant::now());
                    self.social_dictation_seen = snap.n4n0.dictation.as_ref().map(|(n, _)| *n).or(Some(0));
                    self.report_menu();
                    self.backend.n4n0(N4n0Command::Dictate);
                } else {
                    self.report_menu();
                }
                self.dirty_takeover();
            }
            // A picture for the message (VRChat Plus): the Pictures sheet filtered to sendable photos only.
            Action::SocialAttach => {
                let rule = self.social_pick_rule(snap);
                if self.action_facts().social.can_attach {
                    self.social_picking = true;
                    self.recents.set = None;
                    self.recents.set_members.clear();
                    self.facts.gallery_set = None;
                    self.facts.gallery_scroll = 0.0;
                    self.gallery_to = 0.0;
                    self.open_sheet(Sheet::Pictures, mark("Choose a picture to send"), snap);
                } else if let Some(to) = self.social_person(snap) {
                    let why = crate::controller::invite_picture::can_attach_picture(rule.send, rule.vrchat_plus, rule.friend_has_orbiters)
                        .err()
                        .map(crate::controller::invite_picture::denied_text)
                        .unwrap_or_else(|| orbiters_i18n::tr("Sending a picture with an invite needs VRChat Plus."));
                    self.social.said = Some((to, false, why.to_string(), Instant::now()));
                    self.dirty_takeover();
                }
            }
            Action::SocialDetach => {
                self.social.attached = None;
                self.social_thumb = None;
                self.dirty_takeover();
            }
            // A message pressed (batch 1202 round 2): Copy and Report… over the composer, as the window's menu offers them.
            Action::SocialSelect(sel) => {
                self.social.selected = if self.social.selected == Some(sel) { None } else { Some(sel) };
                self.social.report = None;
                self.dirty_takeover();
            }
            Action::SocialDeselect => {
                (self.social.selected, self.social.report) = (None, None);
                self.dirty_takeover();
            }
            // Copied on the computer (the service's clipboard, as N4N0's chat does in VR): what the message says, or the bubble's words.
            Action::SocialCopy => {
                if let Some(sel) = self.social.selected {
                    let shown = match sel {
                        panels::SocialSel::Line(i) => self.facts.social.lines.get(i).map(|l| if l.quote.trim().is_empty() { l.words.clone() } else { l.quote.trim().to_string() }),
                        panels::SocialSel::Answer(i) => self.facts.talk_lines.get(i).map(|(_, t)| t.clone()),
                    };
                    let text = panels::social_sheet::message_of(snap, self.social.open, sel).map(|m| m.text).filter(|t| !t.is_empty()).or(shown);
                    if let Some(text) = text {
                        self.backend.n4n0(N4n0Command::CopyText { text });
                        self.social.copied_at = Some(Instant::now());
                    }
                }
                self.dirty_takeover();
            }
            Action::SocialReport => {
                self.social.report = Some((None, false));
                self.dirty_takeover();
            }
            Action::SocialReason(i) => {
                if let Some(report) = self.social.report.as_mut() {
                    report.0 = Some(i);
                }
                self.dirty_takeover();
            }
            Action::SocialInclude => {
                if let Some(report) = self.social.report.as_mut() {
                    report.1 = !report.1;
                }
                self.dirty_takeover();
            }
            Action::SocialReportCancel => {
                self.social.report = None;
                self.dirty_takeover();
            }
            // Exactly what the page showed goes (the window's `confirmed`), to Orbiters' pipeline through the service; no note from here.
            Action::SocialReportSend => {
                let message = self.social.selected.and_then(|sel| panels::social_sheet::message_of(snap, self.social.open, sel));
                if let (Some(m), Some((Some(reason), include))) = (message, self.social.report) {
                    let reasons = crate::parts::social::reasons(m.kind);
                    if let Some((code, _)) = reasons.get(reason) {
                        let report = crate::parts::social::confirmed(&m, code, "", include);
                        self.backend.social(crate::controller::social::Command::Report { report, epoch: snap.n4n0.account_epoch });
                        (self.social.selected, self.social.report) = (None, None);
                    }
                }
                self.dirty_takeover();
            }
            // Loaded at once: ringed here before the settings say it back, and the page stays.
            Action::AvatarGunPick(i) => {
                let id = self.action_facts().avatar_gun.tiles.get(i).map(|t| t.id.clone());
                if let Some(pick) = id.as_deref().and_then(|id| self.gun_store.find(id)) {
                    let mut changed = snap.settings.clone();
                    changed.avatar_gun.loaded = Some(pick.loaded());
                    self.backend.save_changes(&snap.settings, &changed);
                    self.gun_picked = Some((pick.id.clone(), Instant::now()));
                    if let Some(panel) = self.takeover.as_mut() {
                        panel.dirty = true;
                    }
                }
            }
            Action::Booster => {
                // Its Details page stays as it was left, as every sheet's state does; only its one question starts over.
                self.booster_asking = false;
                self.open_sheet(Sheet::Booster, mark("FPS booster"), snap);
            }
            Action::Closing => self.open_sheet(Sheet::Closing, crate::closing_look::TITLE, snap),
            Action::Settings => {
                self.open_sheet(Sheet::Settings, orbiters_i18n::tr("Settings"), snap);
                // The sound devices there are, read off this thread: it is COM, and may take a moment.
                let (tx, rx) = mpsc::channel();
                self.audio_outputs_coming = Some(rx);
                std::thread::Builder::new().name("orbit-sound-devices".into()).spawn(move || {
                    let _ = tx.send(crate::audio_devices::list(crate::audio_devices::Flow::Output).unwrap_or_default());
                }).or_log("a thread could not be started");
            }
            Action::Translate => self.open_sheet(Sheet::Translate, mark("Translation"), snap),
            Action::Set(pick) => self.set(pick, snap),
            Action::CloseSheet => self.close_sheet(),
            // Enzo: hidden across menu openings and restarts until "Show Orbiters" is pressed.
            Action::Hide => {
                self.set_hidden(!self.hidden);
                self.cancel();
            }
            // Asked for, never by itself: it waits for VRChat to have put it on and for the kit to be seen (camera-core).
            Action::ShareTo(id) | Action::SharePublic(id) | Action::ShareConfirm(id) | Action::ShareDismiss(id) | Action::ShareSee(id) | Action::ShareMake(id, _) | Action::ChooserSend(id) | Action::ShareWaitCancel(id, _)
                if snap.explorer.offer.as_ref().is_none_or(|o| o.id != id) => {}
            Action::ShareTo(id) => {
                if self.facts.desktop {
                    // On a screen, the window's own share dialog, on its friends (the camera's picture cannot be covered there).
                    if let Some(offer) = snap.explorer.offer.as_ref() {
                        self.backend.show_page(&format!("share-to:{}", offer.key)); // i18n: not shown (a page's name for the app)
                    }
                } else {
                    self.share.confirming = None;
                    // A code's page takes the same place: the chooser takes it.
                    self.close_web();
                    self.share.chooser = Some(camera_share::Chooser::open(id, &self.backend, snap));
                }
                self.camera_dirty();
            }
            // The picture just taken, on the sheet: in 3D, or how far that is.
            Action::ShareMake(_, make) => {
                if let Some(offer) = snap.explorer.offer.as_ref() {
                    self.make_3d(PathBuf::from(&offer.key), make, snap);
                }
            }
            Action::ShareSee(_) => {
                if let Some(offer) = snap.explorer.offer.as_ref() {
                    self.show_capture(PathBuf::from(&offer.key), snap);
                }
            }
            Action::SharePublic(id) => {
                self.share.chooser = None;
                self.share.public(id, snap, &self.backend);
                self.camera_dirty();
            }
            Action::ShareConfirm(id) => {
                self.share.confirm(id, &self.backend);
                self.camera_dirty();
            }
            // "Share 3D capture" (REQUEST18 3): for the capture offered now only. Public and irreversible in practice: asked the
            // first time, as "Share publicly" is beside the camera, and shared through the same flow.
            Action::ShareHere(id) => {
                if let Some(here) = snap.explorer.share_here.as_ref().filter(|h| crate::controller::explorer::offer_id(&h.key) == id) {
                    if snap.settings.explorer.public_confirmed {
                        self.backend.explorer(crate::controller::explorer::Command::ShareCapture { key: here.key.clone(), confirmed: false });
                    } else {
                        self.share_asking = Some(id);
                    }
                }
                self.share_here_dirty();
            }
            Action::ShareHereYes(id) => {
                if self.share_asking.take() == Some(id) {
                    if let Some(here) = snap.explorer.share_here.as_ref().filter(|h| crate::controller::explorer::offer_id(&h.key) == id) {
                        self.backend.explorer(crate::controller::explorer::Command::ShareCapture { key: here.key.clone(), confirmed: true });
                    }
                }
                self.share_here_dirty();
            }
            Action::ShareHereClose(id) => {
                self.share_asking = None;
                if let Some(here) = snap.explorer.share_here.as_ref().filter(|h| crate::controller::explorer::offer_id(&h.key) == id) {
                    self.backend.explorer(crate::controller::explorer::Command::ShareHereDismiss { key: here.key.clone() });
                }
                self.share_here_dirty();
            }
            Action::ShareHereNo => {
                self.share_asking = None;
                self.share_here_dirty();
            }
            Action::ShareCancelConfirm => {
                self.share.confirming = None;
                self.camera_dirty();
            }
            Action::ShareWaitCancel(id, public) => {
                self.backend.explorer(crate::controller::explorer::Command::ShareCancel { offer: id, public });
                self.camera_dirty();
            }
            Action::ShareDismiss(id) => {
                self.share.confirming = None;
                self.share.chooser = None;
                self.backend.explorer(crate::controller::explorer::Command::OfferDismiss { offer: id });
                self.camera_dirty();
            }
            Action::ChooserPerson(key) => {
                if self.share.chooser.as_mut().is_some_and(|c| c.toggle(key)) {
                    self.camera_dirty();
                }
            }
            Action::ChooserPage(next) => {
                if let Some(c) = self.share.chooser.as_mut() {
                    c.step(next);
                    self.camera_dirty();
                }
            }
            Action::ChooserSend(id) => {
                self.share.send(id, &self.backend);
                self.camera_dirty();
            }
            Action::ChooserClose => {
                self.share.chooser = None;
                self.camera_dirty();
            }
            Action::ChooserRetry => {
                let backend = self.backend.clone();
                if let Some(c) = self.share.chooser.as_mut() {
                    c.load(&backend, snap);
                    self.camera_dirty();
                }
            }
            Action::DemoAvatar => {
                if snap.can_switch_demo_avatar() {
                    self.backend.switch_demo_avatar();
                } else {
                    out.clicked = false;
                }
            }
            // The page in the computer's browser: only when asked, here.
            Action::WebOpen => {
                if !self.web_picture_is_current() { return; }
                if let Some(url) = self.web.as_ref().map(|w| w.url.clone()) {
                    // On a thread of its own: the shell's open can take seconds (a browser starting) and runs COM and its own
                    // message loop, none of which may happen on the thread that draws VR (K-qr-page: Orbiters' overlay ended
                    // at this press on 2026-11-14).
                    crate::overlay::vr_log::line(&format!("camera page: opening {} in the browser", panels::web_host(&url))); // i18n: not shown (a log's line)
                    let spawned = std::thread::Builder::new().name("open-in-browser".into()).spawn(move || {
                        let at = Instant::now();
                        match crate::controller::open_url(&url) {
                            Ok(()) => crate::overlay::vr_log::line(&format!("camera page: the browser was asked in {} ms", at.elapsed().as_millis())), // i18n: not shown (a log's line)
                            Err(e) => crate::overlay::vr_log::line(&format!("camera page: the browser did not open: {e:#}")), // i18n: not shown (a log's line)
                        }
                    });
                    if let Err(e) = spawned {
                        crate::overlay::vr_log::line(&format!("camera page: the browser could not be asked: {e}")); // i18n: not shown (a log's line)
                    }
                }
            }
            Action::WebRetry => {
                if !self.web_picture_is_current() { return; }
                if let Some(web) = self.web.as_mut() {
                    web.retry();
                }
                self.camera_dirty();
            }
            Action::WebClose => {
                if !self.web_picture_is_current() { return; }
                self.close_web();
                self.camera_dirty();
            }
            Action::WebPage => {
                if !self.web_picture_is_current() { return; }
                if let Some(web) = self.web.as_mut() {
                    web.press();
                }
            }
            Action::Idle => {}
        }
    }

    /// The pointer's button went up.
    /// Whatever is held ends without being let go, because its menu went away (a lost headset pose, the walking stick, the
    /// dashboard): nothing is done, nothing is saved. A press in a list is not run later, a held slider is not saved where it
    /// was, a colour being chosen goes back to the saved one, the page under a hold is not clicked (OVL2-17: `release` ran
    /// all of these, so an invite could be sent by walking).
    pub fn cancel(&mut self) {
        if let Some(web) = self.web.as_mut() {
            web.cancel();
        }
        self.booster_held = None;
        self.smoothing_held = None;
        if self.hue_held.take().is_some() {
            let saved = crate::appearance::orbit(&self.backend.view().settings);
            self.facts.orbit = saved;
            panels::set_style(&saved);
            self.paint_all_again();
        }
        if self.turning.take().is_some() {
            if let Some(view) = &self.sheet_view {
                view.hold(false);
            }
        }
        if let Some(c) = &mut self.clip { c.finish(None, false); }
        self.seeking = None;
        self.volume_held = None;
        self.share_held = None;
        self.backspace_held = None;
        // An action a real let-go already earned (`pressed_late`, with the facts it was pressed on) is not cancelled: it runs once,
        // at the next turn, menu or not ([`Panels::run_pending`]; verify-vr: a menu closing before that turn erased it).
        if let Some(drag) = self.drag.take() {
            // A list being dragged comes to rest as when let go, with no throw.
            if drag.moved && !drag.bar {
                if let Some(sheet) = self.facts.sheet {
                    let (at, max) = (self.facts.gallery_scroll, panels::max_scroll(sheet, &self.facts));
                    if at >= 0.0 && at <= max {
                        self.gallery_to = panels::snap_scroll(sheet, &self.facts, at);
                    }
                }
            }
        }
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if panel.pressed.take().is_some() {
                panel.dirty = true;
            }
        }
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.cancel_alone();
        }
        self.stage.host.dirty = true;
    }

    pub fn release(&mut self) {
        self.backspace_held = None;
        if let Some(page) = self.launcher.as_mut() {
            page.release();
        }
        if let Some(web) = self.web.as_mut() {
            web.release();
        }
        // A share button let go: only on what was pressed, and only while it is still there (a part gone under the
        // trigger, or another picture's, commits nothing).
        if let Some(held) = self.share_held.take() {
            let on_it = self.list.iter().any(|p| p.hover.and_then(|i| p.items.get(i)).is_some_and(|item| item.action == held));
            if on_it {
                let snap = self.backend.view();
                self.act(held, &snap, &mut Pressed::default());
            }
        }
        if let Some(held) = self.booster_held.take() {
            let snap = self.backend.view();
            let level = self.sheet_pointer.map_or(held, |p| panels::booster_level_at(p.x));
            self.booster_pick(panels::BoosterPick::Level(level), &snap);
        }
        if let Some((which, held)) = self.smoothing_held.take() {
            // Where it was let go.
            let ms = self.sheet_pointer.map_or(held, |p| panels::smoothing_at(p.x));
            let patch = panels::Smoothed::patch(which, ms, Some(self.backend.view().settings.tracking.ms));
            // A headset's session says when a held slider was saved (camera-layout-9: never before its trigger is up).
            if crate::steamvr_start::sandbox_test_app() {
                crate::overlay::vr_log::line(&format!("sheet: smoothing {which:?} let go at {ms} ms, {}", if patch.is_some() { "saved" } else { "nothing to save" })); // i18n: not shown (a log's line)
            }
            if let Some(patch) = patch {
                self.backend.patch_smoothing(patch);
            }
        }
        if let Some((held, _)) = self.hue_held.take() {
            // Where it was let go, not the last colour a slow frame showed.
            let colour = self.sheet_pointer.map_or(held, |p| panels::hue_at(p.x));
            if colour != held {
                self.show_hue(colour);
                self.hue_held = None;
            }
            let patch = if self.facts.sheet == Some(Sheet::Closing) { serde_json::json!({ "closing_color": colour }) } else if self.facts.orbit.theme == MenuLook::Retro { serde_json::json!({ "retro_color": colour }) } else { serde_json::json!({ "accent": colour, "accent_own": true }) };
            self.backend.patch_settings(serde_json::json!({ "orbit": patch }));
        }
        if self.turning.take().is_some() {
            if let Some(view) = &self.sheet_view {
                view.hold(false);
            }
        }
        if let Some(c) = &mut self.clip { c.finish(self.sheet_pointer.map(|p| p.x), true); }
        if let Some(fraction) = self.seeking.take() {
            self.seek_late = Some(fraction);
        }
        if let Some(held) = self.volume_held.take() {
            // Where it was let go.
            let percent = self.sheet_pointer.and_then(|p| panels::volume_at(&self.facts, p.x)).unwrap_or(held);
            if self.volume_sent.is_none_or(|(sent, _)| sent != percent) {
                self.volume_late = Some(percent);
            }
        }
        if let Some(drag) = self.drag.take() {
            if !drag.moved {
                if drag.action.is_some() {
                    self.keep_earned();
                }
                self.pressed_late = drag.action;
            }
            let now = self.turn_at.unwrap_or_else(Instant::now);
            self.throw = drag.throw(now);
            if drag.moved {
                let max = self.facts.sheet.map_or(0.0, |sheet| panels::max_scroll(sheet, &self.facts));
                let x = self.facts.gallery_scroll;
                self.scroller.thrown(x - x.clamp(0.0, max), self.throw, now);
            }
            // Let go with no throw: to rest as well. Past an end it comes back by itself.
            if drag.moved && !drag.bar && self.throw == 0.0 {
                if let Some(sheet) = self.facts.sheet {
                    let (at, max) = (self.facts.gallery_scroll, panels::max_scroll(sheet, &self.facts));
                    if at >= 0.0 && at <= max {
                        self.gallery_to = panels::snap_scroll(sheet, &self.facts, at);
                    }
                }
            }
        }
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if panel.pressed.take().is_some() {
                panel.dirty = true;
            }
        }
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.release_alone();
        }
        self.stage.host.dirty = true;
    }
}
