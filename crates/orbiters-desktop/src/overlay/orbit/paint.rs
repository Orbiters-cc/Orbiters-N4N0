//! Serial, async worker, desktop-GPU, and VR-GPU painting pipelines for orbit panels.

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

/// The capture turning on the sheet as its page shows it: its newest picture as the page's texture, how it is getting on, and whether it is drawn straight to the
/// screen, under a place the page leaves clear.
fn opened_view(view: &sheet_view::SheetView, frame: &mut Option<sheet_view::Frame>, texture: &mut Option<TextureHandle>, plate: &mut Vec<[f32; 2]>, load: impl FnOnce(ColorImage) -> TextureHandle) -> panels::OpenedView {
    if let Some(frame) = frame.take() {
        let image = ColorImage::from_rgba_premultiplied(frame.size, &frame.rgba);
        match texture {
            Some(texture) => texture.set(image, TextureOptions::LINEAR),
            None => *texture = Some(load(image)),
        }
        *plate = frame.plate;
    }
    panels::OpenedView {
        picture: texture.as_ref().map(|t| t.id()),
        plate: plate.clone(),
        failed: match view.state() {
            sheet_view::ViewState::Failed(why) => Some(why),
            _ => None,
        },
        sharpening: view.sharpening(),
        straight: view.straight(),
    }
}

impl Panels {
    /// Paints what changed and hands each new picture to `show`, with the part that changed. Nothing changed: nothing happens, at no cost.
    pub(super) fn native_paint_facts(&mut self, sheet: Sheet, snap: &Snapshot) -> Facts {
        let now = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let stage = &mut self.stage;
        let panel = self.takeover.as_mut().expect("a native page");
        let art = &self.art;
                    let items_at = Instant::now();
                    let items = panels::sheet_items(sheet, &self.facts);
                    crate::overlay::record_phase(4, items_at.elapsed());
                    let ctx = stage.canvas.textures.clone();
                    let mut facts = self.facts.clone();
                    if let (Sheet::Problem, Some(shot)) = (sheet, self.problem.board.shot()) {
                        let key = format!("problem {}", shot.id); // i18n: not shown (a key of the picture cache)
                        facts.problem.picture = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key, shot.image.clone(), TextureOptions::LINEAR)).id());
                    }
                    if matches!(sheet, Sheet::Social | Sheet::All) {
                        let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                        social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, sheet == Sheet::Social, false, sheet == Sheet::All);
                    }
                    if let (Sheet::Social, Some((key, image))) = (sheet, &self.social_thumb) {
                        let id = panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key.clone(), image.clone(), TextureOptions::LINEAR)).id();
                        facts.social.attached_picture = Some((id, image.size));
                    }
                    if sheet == Sheet::All {
                        // What All tools' large tiles hold, for real.
                        let (captures, any) = self.recents.newest();
                        let ctx = &ctx;
                        let texture = |i: usize, panel: &mut Panel| -> Option<TextureId> {
                            let loaded = self.recents.loaded.get(i)?;
                            let image = loaded.image.as_ref()?;
                            let name = loaded.key.to_string_lossy().to_string();
                            Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id())
                        };
                        let shown: Vec<(TextureId, String)> = captures.into_iter().filter_map(|i| Some((texture(i, panel)?, self.recents.loaded.get(i)?.title.clone()))).collect();
                        facts.hero_capture_names = shown.iter().map(|s| s.1.clone()).collect();
                        facts.hero_captures = shown.into_iter().map(|s| s.0).collect();
                        facts.hero_picture = any.and_then(|i| texture(i, panel));
                    }
                    if let Some(clip) = &mut self.clip { clip.paint(&mut facts, |img| ctx.load_texture("sheet-clip", img, TextureOptions::LINEAR)); }
                    if let Some(view) = &self.sheet_view {
                        facts.opened_view = Some(opened_view(view, &mut self.view_frame, &mut self.view_texture, &mut self.view_plate, |image| ctx.load_texture("sheet-view", image, TextureOptions::LINEAR)));
                    }
                    if let (Sheet::Launcher | Sheet::Arrange, Some(page)) = (sheet, self.launcher.as_mut()) {
                        facts.launcher = page.picture(&mut panel.pictures, |name, image| ctx.load_texture(name, image, TextureOptions::LINEAR));
                    }
                    if let (Sheet::Closing, Some(page)) = (sheet, self.closing_page.as_mut()) {
                        facts.closing.pictures = page.pictures(|image| ctx.load_texture("closing-effect", image, TextureOptions::LINEAR));
                    }
                    if sheet == Sheet::Pictures {
                        let ctx = &ctx;
                        for item in &items {
                            let (panels::Look::Capture(n) | panels::Look::BigPicture(n)) = item.look else { continue };
                            let Some(loaded) = self.recents.tile(n) else { continue };
                            if let Some(image) = &loaded.image {
                                let name = loaded.key.to_string_lossy().to_string();
                                let id = panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id();
                                facts.recent_pictures.push((n, id));
                            } else if let Some(id) = self.gallery_world_pictures.get(&loaded.world_id).filter(|_| loaded.session && !loaded.has_view) {
                                facts.recent_pictures.push((n, *id));
                            }
                        }
                        if let Some((crate::worlds::Picture::Shot { path, .. }, Some(image))) = &self.recents.big {
                            let name = format!("large {}", path.display()); // i18n: not shown (a key of the picture cache)
                            facts.opened_picture = Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("large", image.clone(), TextureOptions::LINEAR)).id());
                        }
                    }
                    if let (Some((key, image)), Sheet::All) = (art, sheet) {
                        let ctx = &ctx;
                        facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                    }

        // The avatar gun's and Public Avatars' avatars in view: their pictures, kept on this computer or read through the service, as on a
        // screen. Batch 1205 (Enzo: they "load instantly in the desktop window but slowly or not at all in the overlay"): this copy of the
        // screen's facts had not their two blocks, and the headset's pages never asked for one picture (`flows::public_avatars_kept_pictures_*`).
        avatar_pictures_into(&mut facts, sheet, &mut self.gun_pictures, &mut self.avatar_pictures, &mut self.widget_pictures, &self.backend, gun_chosen(snap), &stage.painter.ctx, &ctx, now);
        // Both native and shared pages use the stage's one texture context.
        if sheet == Sheet::All {
            if let Some(id) = stage.host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url)) {
                let key = format!("world-video {id}"); // i18n: not shown (texture cache key)
                if !panel.pictures.contains_key(&key) { if let Some(image) = stage.host.image(&id) { panel.pictures.insert(key.clone(), ctx.load_texture("world-video", image, TextureOptions::LINEAR)); } }
                facts.world_video_picture = panel.pictures.get(&key).map(|t| t.id());
            }
        }
        facts
    }

    /// What a part showing the rows from `top` on of the sheet's one picture lacks of it, in its own pixels: all of it; or, where it holds the picture this
    /// one was painted from (`holds`; None, nothing yet), only what changed since, and nothing where none of that is in its rows.
    pub(super) fn rows_to_hand_on(sheet: Option<&page_painter::CompleteSheet>, holds: Option<u64>, px: [u32; 2], top: u32) -> Option<[u32; 4]> {
        let whole = [0, 0, px[0], px[1]];
        let (Some(sheet), Some(holds)) = (sheet, holds) else { return Some(whole) };
        let area = sheet.change.to_hand_on(holds, sheet.px)?;
        let (from, to) = (area[1].max(top), area[3].min(top + px[1]));
        (from < to && area[0] < area[2].min(px[0])).then(|| [area[0], from - top, area[2].min(px[0]), to - top])
    }

    pub(super) fn paint_spec(panel: &Panel) -> page_painter::PartSpec {
        page_painter::PartSpec { zone: panel.zone, token: panel.token, canvas_id: panel.canvas.id, ctx: panel.canvas.ctx().clone(), shared: panel.canvas.shared_ctx(), px: panel.px, logical: panel.logical, pointer: panel.pointer, pressed: panel.pressed.and_then(|i| panel.items.get(i)).map(|i| i.action) }
    }
    pub(super) fn publish_page(&mut self, frame: &page_painter::Frame, show: &mut impl FnMut(&Panel, [u32; 4])) -> bool {
        let Some(page) = self.takeover.as_ref() else { return false };
        if page.px != frame.px { return false; }
        // The sheet's picture last published here, of which this one says what it changed.
        let published = if page.painted { page.holds } else { 0 };
        let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) else { return false };
        let Some((header, spec)) = frame.header.as_ref().zip(frame.header_spec.as_ref()) else { return false };
        if back.px != spec.px { return false; }
        let at = Instant::now();
        let pressed = back.pressed.and_then(|i| back.items.get(i)).map(|i| i.action);
        // The sheet's one picture, which each of the two shows its rows of; or their own, where the page is not in its sheet yet.
        let sheet = frame.composed.as_ref();
        // This head may say it is as it was and the picture still hold another head than the one shown: the one painted before it was never read (the
        // pill's last step, with a picture of the page alone made in its place), and what that one changed is carried in this one's area
        // (`Change::after_untaken`). So where the area reaches the head's rows, those rows are compared with the ones shown: the pill stayed where its
        // step before last had left it until something else painted the head (review of 9fd6c694). A headset's texture takes the area itself.
        let head_owed = |back: &Panel| sheet.is_some_and(|c| {
            let Some(area) = c.change.to_hand_on(published, c.px) else { return false };
            let row = c.px[0] as usize * 4;
            area[1] < c.top && {
                let rows = area[1] as usize * row..area[3].min(c.top) as usize * row;
                back.pixels().get(rows.clone()) != c.pixels.get(rows)
            }
        });
        let changed = !back.painted || match &header.pixels { Some(pixels) => !same_picture(true, back.shown_pixels.as_ref(), pixels), None => header.changed || head_owed(back) };
        // Of that one picture each is handed only what it lacks: a step of the lit tab's pill is a strip of the head, and nothing of the page. Handed whole
        // at each step, a tab switch on a desktop was 15 megapixels to its two windows instead of 1.4 (review of 2b8b3f69).
        let back_part = Self::rows_to_hand_on(sheet, back.painted.then_some(back.holds), back.px, 0).filter(|_| changed);
        back.shown_pixels = sheet.map(|c| c.pixels.clone()).or_else(|| header.pixels.clone());
        back.shown_rows = None;
        // Not shown this time, it no longer follows the sheet's picture step by step: whole the next time.
        back.holds = sheet.filter(|_| back_part.is_some()).map_or(0, |c| c.change.number);
        back.items.clone_from(&header.items);
        back.hover = back.pointer.and_then(|p| panels::hit(&back.items, p)); back.pressed = pressed.and_then(|a| back.items.iter().position(|i| i.action == a));
        back.canvas.ran |= frame.header_spec.as_ref().is_some_and(|spec| spec.canvas_id == back.canvas.id);
        back.painted = true; back.again = false; back.dirty = header.hover != back.hover || header.pressed != back.pressed;
        back.displayed = Some(frame.facts.clone());
        crate::overlay::record_phase(3, at.elapsed());
        if let Some(part) = back_part { show(back, part); }
        let at = Instant::now();
        let page = self.takeover.as_mut().unwrap();
        let first = !page.painted;
        // What changed is told in whole tiles of the painter, so a strip of the head's last tile reaches a few rows into the page, where nothing
        // changed. So few rows are compared with what the page shows (some thousand pixels, never the page): the same, it is handed nothing.
        let page_part = Self::rows_to_hand_on(sheet, page.painted.then_some(page.holds), page.px, sheet.map_or(0, |c| c.top)).filter(|part| {
            let Some(sheet) = sheet.filter(|_| part[3] - part[1] <= COMPARED_ROWS) else { return true };
            let (shown, row) = (page.pixels(), page.px[0] as usize * 4);
            let new = sheet.pixels.get(sheet.top as usize * row..);
            (part[1] as usize..part[3] as usize).any(|y| {
                let run = y * row + part[0] as usize * 4..y * row + part[2] as usize * 4;
                shown.get(run.clone()).is_none() || shown.get(run.clone()) != new.and_then(|new| new.get(run))
            })
        });
        page.holds = sheet.map_or(0, |c| c.change.number);
        page.shown_pixels = sheet.map(|c| c.pixels.clone()).or_else(|| frame.pixels.clone());
        page.shown_rows = sheet.map(|c| { let row = c.px[0] as usize * 4; c.top as usize * row..(c.top + frame.px[1]) as usize * row });
        page.items.clone_from(&frame.items);
        page.hover = match &frame.scene {
            page_painter::Scene::Native => self.sheet_pointer.and_then(|p| panels::hit(&frame.items, p)),
            page_painter::Scene::Menu { menu, hide_keyboard, .. } => self.sheet_pointer.and_then(|p| {
                if panels::states_sheet::on_states(menu) {
                    return panels::states_sheet::menu_hit(menu, frame.facts.deleting_state.as_deref(), p);
                }
                panels::history_sheet::menu_hit(menu, *hide_keyboard, frame.facts.history.rows.len(), frame.facts.video_cacher, p).or_else(|| {
                    if *hide_keyboard && menu.shows_keyboard() && p.y >= KEYS_TOP {
                        None
                    } else {
                        layout::hit_pointable(layout::shown(menu), menu, p.x, p.y).map(|(n, _)| n)
                    }
                })
            }),
            page_painter::Scene::Worlds(_) => None,
        };
        page.painted = true; page.again = false; page.dirty |= first || page.hover != frame.hover || page.pressed != frame.pressed;
        page.displayed = Some(frame.facts.clone());
        crate::overlay::record_phase(3, at.elapsed());
        if let Some(part) = page_part { show(page, part); }
        if let (Some(worlds), page_painter::Scene::Worlds(scene)) = (&mut self.stage.worlds, &frame.scene) { worlds.present_paint(scene.clone()); }
        self.stage.canvas.ran = true;
        self.stage.presented = Some((self.stage.epoch, frame.facts.clone(), frame.time));
        self.stage.presented_scene = Some(frame.scene.clone());
        self.stage.sheet_picture = frame.composed.clone();
        self.stage.stale = false;
        true
    }
    pub(super) fn paint_async_non_sheet_parts(&mut self, time: f64, show: &mut impl FnMut(&Panel, [u32; 4])) {
        if self.stage.painter.is_started() && self.stage.painter.has_part_activity() {
            let live: Vec<_> = self.list.iter().filter(|p| p.zone != Zone::SheetBack || self.takeover.is_none()).map(|p| (p.zone, p.token)).collect();
            let (ready, failed, page_failed) = self.stage.painter.poll_parts(&live);
            for frame in ready {
                if let Some(panel) = self.list.iter_mut().find(|p| p.zone == frame.zone && p.token == frame.token) {
                    if panel.px[0] as usize * panel.px[1] as usize * 4 != frame.pixels.len() { continue; }
                    let first = !panel.painted;
                    // The same picture as the one shown (the worker found no damage and handed back what it had): not uploaded
                    // to SteamVR again (OVL2-20: every change of any fact re-uploaded every part's whole texture).
                    let unchanged = same_picture(panel.painted, panel.shown_pixels.as_ref(), &frame.pixels);
                    if !unchanged {
                        panel.acknowledged = Some(Shown { pixels: panel.shown_pixels.clone(), items: panel.items.clone(), mask: panel.mask.clone(), painted: panel.painted, displayed: panel.displayed.clone() });
                    }
                    let part = frame.change.to_hand_on(if panel.painted { panel.holds } else { 0 }, panel.px);
                    panel.holds = frame.change.number;
                    panel.shown_pixels = Some(frame.pixels); panel.shown_rows = None; panel.items = frame.items; panel.mask = frame.mask;
                    panel.hover = panel.pointer.and_then(|p| panels::hit(&panel.items, p));
                    panel.dirty |= first || panel.hover != frame.hover || panel.pressed != frame.pressed;
                    panel.canvas.ran = true;
                    panel.painted = true; panel.again = false; panel.displayed = Some(frame.facts);
                    if !unchanged {
                        show(panel, part.unwrap_or([0, 0, panel.px[0], panel.px[1]]));
                    }
                }
            }
            // What the painter could not paint is asked for again (verify2: a settled part stayed blank after a contained panic).
            for panel in self.list.iter_mut().filter(|p| failed.contains(&p.zone)) {
                panel.dirty = true;
            }
            if page_failed {
                if let Some(page) = self.takeover.as_mut() {
                    page.dirty = true;
                }
            }
        }
        let now = Instant::now();
        let mut shared_facts: Option<std::sync::Arc<Facts>> = None;
        for panel in &mut self.list {
            if panel.retry_at.is_some_and(|at| now >= at) {
                panel.retry_at = None;
                panel.dirty = true;
            }
            if !panel.dirty || (panel.zone == Zone::SheetBack && self.takeover.is_some()) { continue; }
            let needs_custom = (panel.zone == Zone::CameraWeb && self.web.as_ref().is_some_and(|w| w.frame.is_some()))
                || (matches!(panel.zone, Zone::WheelPlaying | Zone::WingPlaying | Zone::QmStrip | Zone::WheelVeil | Zone::WheelCaption | Zone::QmCaption) && self.art.is_some())
                || (panel.zone == Zone::QmShare && self.share_thumb.as_ref().is_some_and(|(_, img)| img.is_some()) && self.facts.share_here.is_some())
                || panel.zone == Zone::WingSocial;
            let facts = if !needs_custom {
                shared_facts.get_or_insert_with(|| std::sync::Arc::new(self.facts.clone())).clone()
            } else {
                let mut facts = self.facts.clone();
                if let (Zone::CameraWeb, Some(web)) = (panel.zone, self.web.as_mut()) {
                    if let Some(image) = web.frame.as_ref() {
                        let texture = panel.pictures.entry("web".to_string()).or_insert_with(|| panel.canvas.textures.load_texture("web", image.clone(), TextureOptions::LINEAR));
                        if web.fresh { texture.set(image.clone(), TextureOptions::LINEAR); web.fresh = false; }
                        if let Some(page) = facts.camera.web.as_mut() { page.picture = Some(texture.id()); }
                    }
                }
                if matches!(panel.zone, Zone::WheelPlaying | Zone::WingPlaying | Zone::QmStrip | Zone::WheelVeil | Zone::WheelCaption | Zone::QmCaption) {
                    if let Some((key, image)) = &self.art {
                        facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| panel.canvas.textures.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                    }
                }
                if let (Zone::QmShare, Some((key, Some(image))), Some(tile)) = (panel.zone, &self.share_thumb, facts.share_here.as_mut()) {
                    tile.picture = Some(panel.pictures.entry(key.clone()).or_insert_with(|| panel.canvas.textures.load_texture("share-here", image.clone(), TextureOptions::LINEAR)).id());
                }
                if panel.zone == Zone::WingSocial {
                    let textures = panel.canvas.textures.clone();
                    let load = |name: String, image: ColorImage| textures.load_texture(name, image, TextureOptions::LINEAR);
                    social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, false, true, false);
                }
                std::sync::Arc::new(facts)
            };
            let spec = Self::paint_spec(panel);
            panel.dirty = false;
            self.drawn.pass();
            self.stage.painter.submit_part(page_painter::PartRequest { spec, facts, time, language: orbiters_i18n::language() });
        }
    }

    pub(super) fn paint_async(&mut self, snap: &Snapshot, mut show: impl FnMut(&Panel, [u32; 4])) {
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        self.stage.worker_phases = Default::default();
        self.paint_async_non_sheet_parts(time, &mut show);
        let Some(sheet) = self.facts.sheet.filter(|_| self.takeover.is_some()) else { return };
        let key = match sheet {
            Sheet::Menu => page_painter::Scene::menu_key(&self.stage.host.menu),
            Sheet::Worlds => self.stage.worlds.as_ref().map(|w| w.paint_key()).unwrap_or_default(),
            _ => format!("{sheet:?}"),
        };
        if self.stage.navigation.as_ref().is_some_and(|was| was != &key) {
            self.stage.epoch = self.stage.epoch.wrapping_add(1);
            self.stage.painter.cancel_page(self.stage.epoch);
            self.stage.restore = true;
            self.takeover.as_mut().unwrap().dirty = true;
        }
        self.stage.navigation = Some(key.clone());
        if let Some(frame) = self.stage.painter.take() {
            if frame.matches(self.stage.epoch, Some(sheet), &self.facts.recent) && frame.key() == key && frame.facts.clip.is_some() == self.clip.is_some() {
                if self.publish_page(&frame, &mut show) {
                    self.stage.worker_phases = frame.phases;
                    self.stage.cache.retain(|f| f.key() != key);
                    if frame.facts.clip.is_none() { self.stage.cache.push(frame); }
                    let hold = pages_hold();
                    while self.stage.cache.iter().map(|f| f.bytes()).sum::<usize>() > hold && self.stage.cache.len() > 1 { self.stage.cache.remove(0); }
                } else { self.takeover.as_mut().unwrap().dirty = true; }
            }
        }
        if std::mem::take(&mut self.stage.restore) {
            if let Some(at) = self.stage.cache.iter().position(|f| f.key() == key && (sheet != Sheet::Pictures || f.facts.recent == self.facts.recent)) {
                let frame = self.stage.cache.remove(at);
                if !self.publish_page(&frame, &mut show) { self.stage.restore = true; }
                self.stage.cache.push(frame);
            } else if self.stage.presented_scene.as_ref().zip(self.stage.presented.as_ref()).is_none_or(|(scene, (_, facts, _))| scene.key(facts.sheet.unwrap_or(sheet)) != key) {
                // First visits have no stale targets and no A body under a B header. The page left stays SEEN (head and body together, one picture) until the
                // next one's first picture replaces it: marking them unpainted hid the sheet's overlay for the frames the worker took (I-pageflash). Nothing on it
                // answers a pointer meanwhile (`stale`).
                let page = self.takeover.as_mut().unwrap(); page.items.clear(); page.hover = None; page.pressed = None; page.dirty = true;
                self.stage.stale = page.painted;
                if let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) { back.items.clear(); back.hover = None; back.pressed = None; back.dirty = true; }
            }
        }
        let Some(back) = self.list.iter().find(|p| p.zone == Zone::SheetBack) else { return };
        let top = self.takeover.as_ref().and_then(|page| vr::page_row(back, page));
        let header = Self::paint_spec(back);
        // What the page itself has to paint, apart from its sheet's head.
        let page_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted)
            || match sheet { Sheet::Menu => self.stage.host.dirty || self.stage.host.menu.listening || self.stage.host.menu.popping().is_some(), Sheet::Worlds => self.stage.worlds.as_ref().is_some_and(|w| w.wants_paint()), _ => self.stage.remote_pictures.loading() };
        let needs = page_needs || self.list.iter().any(|p| p.zone == Zone::SheetBack && p.dirty);
        if !needs { return; }
        let mut facts = match sheet { Sheet::Menu | Sheet::Worlds => self.facts.clone(), _ => self.native_paint_facts(sheet, snap) };
        // A step of the lit tab's pill with nothing of the page to paint: the worker keeps the page's picture and paints the head alone.
        if let Some(slide) = facts.tab_slide.as_mut() { slide.alone = !page_needs; }
        let scene = match sheet {
            Sheet::Menu => {
                let chosen = self.facts.orbit;
                let retro_here = chosen.theme == MenuLook::Retro;
                let retro = retro_here || snap.settings.n4n0.menu.look == MenuLook::Retro;
                let skin_for = (chosen.accent, orbiters_i18n::language(), orbiters_ui::theme::generation());
                if self.stage.skin_for != skin_for { self.stage.skin_for = skin_for; self.stage.skin = page_skin(chosen.accent); }
                let pictures = self.stage.host.paint_pictures(retro && !retro_here);
                let hide_keyboard = self.facts.no_page_keys();
                let field_focused = !hide_keyboard || self.menu_typing;
                self.stage.host.dirty = false;
                page_painter::Scene::Menu { menu: std::sync::Arc::new(self.stage.host.menu.clone()), skin: self.stage.skin.clone(), retro, hide_keyboard, field_focused, pictures }
            }
            Sheet::Worlds => {
                let Some(worlds) = self.stage.worlds.as_mut() else { return };
                worlds.snapshot_mode(true);
                let scene = worlds.prepare_paint(&self.stage.painter.ctx);
                facts.sheet_hole = scene.hole().map(|r| egui::Rect::from_min_max(r.min * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD), r.max * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD)));
                page_painter::Scene::Worlds(scene)
            }
            _ => { if matches!(sheet, Sheet::Results | Sheet::VideoHistory) { self.stage.host.dirty = false; } page_painter::Scene::Native }
        };
        let page = self.takeover.as_mut().unwrap();
        let request = page_painter::Request { px: self.stage.px, epoch: self.stage.epoch, sheet, facts: std::sync::Arc::new(facts), hover: page.hover, pressed: page.pressed, pointer: self.sheet_pointer, scene, header: Some(header), top, time, language: orbiters_i18n::language() };
        page.dirty = false;
        if let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) { back.dirty = false; }
        self.drawn.pass();
        self.stage.painter.submit(request);
    }

    pub(super) fn take_sheet_picture(&mut self) -> Option<page_painter::CompleteSheet> { self.stage.sheet_picture.take() }

    pub fn paint(&mut self, snap: &Snapshot, mut show: impl FnMut(&Panel, [u32; 4])) {
        // Of the picture handed over last turn, and shown.
        self.say_presented();
        // What may be put back ([`Panel::not_presented`]) is this turn's hand-over only.
        for panel in &mut self.list {
            panel.acknowledged = None;
        }
        self.follow_tab();
        if self.stage.async_pages { self.paint_async(snap, show); return; }
        let mut published = false;
        self.paint_serial(snap, |p, damage| { published |= p.zone == Zone::Takeover; show(p, damage); });
        if published {
            self.stage.presented = Some((self.stage.epoch, std::sync::Arc::new(self.facts.clone()), self.clock.unwrap_or(0.0)));
        }
    }

    pub(super) fn paint_list_serial(&mut self, time: f64, live: bool, skip_sheet_back: bool, show: &mut impl FnMut(&Panel, [u32; 4])) {
        // Borrowed: a copy of what plays's picture was made here every turn a menu was up, painting or not.
        let art = &self.art;
        for panel in &mut self.list {
            if !panel.dirty || (skip_sheet_back && panel.zone == Zone::SheetBack) {
                continue;
            }
            let first = !panel.painted;
            panel.dirty = false;
            let items_at = Instant::now();
            panel.items = panels::items(panel.zone, panel.logical, &self.facts);
            crate::overlay::record_phase(4, items_at.elapsed());
            let mut facts = self.facts.clone();
            // The page over the camera: its texture made once, then given each new picture.
            if let (Zone::CameraWeb, Some(web)) = (panel.zone, self.web.as_mut()) {
                if let Some(image) = web.frame.as_ref() {
                    let ctx = panel.canvas.ctx();
                    let texture = panel.pictures.entry("web".to_string()).or_insert_with(|| ctx.load_texture("web", image.clone(), TextureOptions::LINEAR));
                    if web.fresh {
                        texture.set(image.clone(), TextureOptions::LINEAR);
                        web.fresh = false;
                    }
                    if let Some(page) = facts.camera.web.as_mut() {
                        page.picture = Some(texture.id());
                    }
                }
            }
            if matches!(panel.zone, Zone::WheelPlaying | Zone::WingPlaying | Zone::QmStrip | Zone::WheelVeil | Zone::WheelCaption | Zone::QmCaption) {
                if let Some((key, image)) = art {
                    let ctx = panel.canvas.ctx();
                    facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                }
            }
            if let (Zone::QmShare, Some((key, Some(image))), Some(tile)) = (panel.zone, &self.share_thumb, facts.share_here.as_mut()) {
                let ctx = panel.canvas.ctx();
                tile.picture = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("share-here", image.clone(), TextureOptions::LINEAR)).id());
            }
            if panel.zone == Zone::WingSocial {
                let ctx = panel.canvas.ctx().clone();
                let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, false, true, false);
            }
            orbiters_ui::anim::set_live(panel.canvas.ctx(), live);
            let (zone, size, hover, pressed) = (panel.zone, panel.logical, panel.hover, panel.pressed);
            self.drawn.pass();
            let panel_items = &panel.items;
            panel.canvas.paint(time, |p| panels::paint_with_items(p, zone, size, &facts, panel_items, hover, pressed));
            if let Some(changed) = panel.take_picture() {
                if zone == Zone::CameraVideo { panel.displayed = Some(std::sync::Arc::new(facts)); }
                panel.painted = true;
                show(panel, changed);
            }
            // What loads on a first frame (the mark's pictures) shows on the second.
            panel.dirty = first;
        }
    }

    /// Tessellates the open `Takeover` sheet into egui meshes without running the CPU software rasterizer.
    /// Used by both the Windows Desktop DirectComposition path and the VR direct-D3D11 sheet path.
    #[cfg(windows)]
    pub(super) fn tessellate_takeover_gpu(&mut self, snap: &Snapshot, time: f64, alpha: u8, force: bool) -> Option<(crate::overlay::TessellatedFrame, gpu_sheet::PostSpec)> {
        self.takeover.as_ref()?;
        let sheet = self.facts.sheet?;
        let chosen = self.facts.orbit;
        let retro_here = chosen.theme == MenuLook::Retro;
        let retro_now = retro_here || snap.settings.n4n0.menu.look == MenuLook::Retro;
        {
            let stage = &mut self.stage;
            stage.worker_phases = Default::default();
            if retro_now != stage.retro {
                stage.retro = retro_now;
                stage.host.dirty = true;
            }
            let skin_for = (chosen.accent, orbiters_i18n::language(), orbiters_ui::theme::generation());
            if skin_for != stage.skin_for {
                stage.skin_for = skin_for;
                stage.skin = page_skin(chosen.accent);
                stage.host.dirty = true;
            }
            stage.canvas.set_restyle_off(sheet == Sheet::Menu && !panels::states_sheet::on_states(&stage.host.menu));
        }
        let zoom = self.stage.px[0] as f32 / layout::WIDTH as f32;
        match sheet {
            Sheet::Worlds => {
                let panel_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted);
                let wants = self.stage.worlds.as_ref().is_some_and(|w| w.wants_paint());
                if !(wants || panel_needs || force) {
                    return None;
                }
                let worlds = self.stage.worlds.as_mut()?;
                // Synchronous GPU tessellation runs directly on this thread; disable async CPU snapshot cloning
                // (which `open_sheet` enables for the VR page-worker fallback) so VR Worlds takes the zero-clone path.
                worlds.snapshot_mode(false);
                let cur_scroll = worlds.panel.list_scroll().to_bits() as u64;
                let scroll_moved = self.last_gpu_scroll.is_some_and(|(s, prev)| s == Sheet::Worlds && prev != cur_scroll);
                self.last_gpu_scroll = Some((Sheet::Worlds, cur_scroll));
                self.drawn.pass();
                let (frame, hole) = worlds.tessellate(&mut self.stage.canvas);
                let mut post = gpu_sheet::PostSpec::for_takeover(zoom, alpha, chosen.retro_color);
                post.skip_sig = scroll_moved;
                if let Some(panel) = self.takeover.as_mut() {
                    let first = !panel.painted;
                    panel.painted = true;
                    panel.again = false;
                    panel.dirty = first;
                }
                let mapped_hole = hole.map(|r| {
                    egui::Rect::from_min_max(
                        r.min * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD),
                        r.max * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD),
                    )
                });
                if self.facts.sheet_hole != mapped_hole {
                    self.facts.sheet_hole = mapped_hole;
                    for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
                        back.dirty = true;
                    }
                }
                if self.stage.presented_facts_gen == self.facts_gen {
                    if let Some((epoch, _, t)) = self.stage.presented.as_mut() {
                        *epoch = self.stage.epoch;
                        *t = time;
                    } else {
                        self.stage.presented = Some((self.stage.epoch, std::sync::Arc::new(self.facts.clone()), time));
                    }
                } else {
                    self.stage.presented = Some((self.stage.epoch, std::sync::Arc::new(self.facts.clone()), time));
                    self.stage.presented_facts_gen = self.facts_gen;
                }
                self.stage.stale = false;
                self.stage.restore = false;
                Some((frame, post))
            }
            Sheet::Menu => {
                let animating = self.stage.host.menu.listening || self.stage.host.menu.popping().is_some();
                let panel_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted);
                if !(self.stage.host.dirty || animating || panel_needs || force) {
                    return None;
                }
                self.stage.host.dirty = false;
                let (hover, pressed) = {
                    let panel = self.takeover.as_ref().unwrap();
                    (panel.hover, panel.pressed)
                };
                let retro = self.stage.retro;
                let hide_keyboard = self.facts.no_page_keys();
                let field_focused = !hide_keyboard || self.menu_typing;
                let stage = &mut self.stage;
                let host = &stage.host;
                let picture = |id: &str| -> Option<TextureId> { host.picture(id, retro && !retro_here) };
                let view = View { menu: &host.menu, hover, pressed, picture: &picture, time, skin: &stage.skin };
                self.drawn.pass();
                let frame = stage.canvas.tessellate_frame(time, |p| {
                    draw_menu_sheet(p, &view, &self.facts, retro, hide_keyboard, field_focused);
                });
                let post = gpu_sheet::PostSpec::for_takeover(zoom, alpha, chosen.retro_color);
                if let Some(panel) = self.takeover.as_mut() {
                    let first = !panel.painted;
                    panel.painted = true;
                    panel.again = false;
                    panel.dirty = first;
                }
                if self.stage.presented_facts_gen == self.facts_gen {
                    if let Some((epoch, _, t)) = self.stage.presented.as_mut() {
                        *epoch = self.stage.epoch;
                        *t = time;
                    } else {
                        self.stage.presented = Some((self.stage.epoch, std::sync::Arc::new(self.facts.clone()), time));
                    }
                } else {
                    self.stage.presented = Some((self.stage.epoch, std::sync::Arc::new(self.facts.clone()), time));
                    self.stage.presented_facts_gen = self.facts_gen;
                }
                self.stage.stale = false;
                self.stage.restore = false;
                Some((frame, post))
            }
            sheet => {
                let panel_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted);
                if !(panel_needs || force) {
                    return None;
                }
                let panel = self.takeover.as_mut().unwrap();
                let first = !panel.painted;
                panel.dirty = false;
                let items_at = Instant::now();
                let items = panels::sheet_items(sheet, &self.facts);
                crate::overlay::record_phase(4, items_at.elapsed());
                let ctx = self.stage.canvas.ctx().clone();
                // Recycle the existing `Arc<Facts>` in place on pure scroll ticks (when non-scroll `facts_gen`
                // hasn't changed and no press holds a ref), avoiding a full 80-field `Facts` deep-clone per frame.
                let mut recycled = None;
                if self.stage.presented_facts_gen == self.facts_gen
                    && matches!(sheet, Sheet::Pictures | Sheet::VideoHistory | Sheet::Social)
                    && self.stage.presented.as_ref().is_some_and(|(ep, _, _)| *ep == self.stage.epoch)
                {
                    let can_reuse = panel.displayed.as_ref().is_some_and(|f| {
                        f.sheet == self.facts.sheet
                            && f.gallery_pointed == self.facts.gallery_pointed
                            && f.opened == self.facts.opened
                            && f.gallery_set == self.facts.gallery_set
                            && f.gallery_filter == self.facts.gallery_filter
                            && f.social.heatmap_hover == self.facts.social.heatmap_hover
                            && f.social.open == self.facts.social.open
                            && f.social.scroll_on == self.facts.social.scroll_on
                    });
                    if can_reuse {
                        let prev_displayed = panel.displayed.take();
                        let prev_presented = self.stage.presented.take();
                        if let Some(mut arc) = prev_displayed {
                            drop(prev_presented);
                            if let Some(f) = std::sync::Arc::get_mut(&mut arc) {
                                f.gallery_scroll = self.facts.gallery_scroll;
                                f.social.list_scroll = self.facts.social.list_scroll;
                                f.social.talk_from_end = self.facts.social.talk_from_end;
                                f.recent_pictures.clear();
                                f.opened_picture = None;
                                f.opened_view = None;
                                recycled = Some(arc);
                            }
                        }
                    }
                }
                let was_recycled = recycled.is_some();
                let mut facts_arc = recycled.unwrap_or_else(|| std::sync::Arc::new(self.facts.clone()));
                let facts = std::sync::Arc::get_mut(&mut facts_arc).expect("unique facts arc");
                if matches!(sheet, Sheet::Social | Sheet::All) {
                    // The last frame's faces, as long as their textures are all still there.
                    let there = |id: &TextureId| panel.pictures.values().any(|t| t.id() == *id);
                    let reuse_social_faces = sheet == Sheet::Social && was_recycled && self.social_faces_gen == self.faces_gen && facts.social.pictures.iter().all(|(_, id, _)| there(id));
                    if !reuse_social_faces {
                        let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                        social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, sheet == Sheet::Social, false, sheet == Sheet::All);
                        if sheet == Sheet::Social {
                            self.social_faces_gen = self.faces_gen;
                        }
                    }
                }
                if let (Sheet::Social, Some((key, image))) = (sheet, &self.social_thumb) {
                    facts.social.attached_picture = Some((panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key.clone(), image.clone(), TextureOptions::LINEAR)).id(), image.size));
                }
                if sheet == Sheet::All {
                    let (captures, any) = self.recents.newest();
                    let ctx_ref = &ctx;
                    let texture = |i: usize, panel: &mut Panel| -> Option<TextureId> {
                        let loaded = self.recents.loaded.get(i)?;
                        let image = loaded.image.as_ref()?;
                        let name = loaded.key.to_string_lossy();
                        let id = if let Some(tex) = panel.pictures.get(name.as_ref()) {
                            tex.id()
                        } else {
                            let tex = ctx_ref.load_texture("recent", image.clone(), TextureOptions::LINEAR);
                            let id = tex.id();
                            panel.pictures.insert(name.into_owned(), tex);
                            id
                        };
                        Some(id)
                    };
                    let shown: Vec<(TextureId, String)> = captures.into_iter().filter_map(|i| Some((texture(i, panel)?, self.recents.loaded.get(i)?.title.clone()))).collect();
                    facts.hero_capture_names = shown.iter().map(|s| s.1.clone()).collect();
                    facts.hero_captures = shown.into_iter().map(|s| s.0).collect();
                    facts.hero_picture = any.and_then(|i| texture(i, panel));
                }
                if let Some(clip) = &mut self.clip { clip.paint(facts, |img| ctx.load_texture("sheet-clip", img, TextureOptions::LINEAR)); }
                if let Some(view) = &self.sheet_view {
                    facts.opened_view = Some(opened_view(view, &mut self.view_frame, &mut self.view_texture, &mut self.view_plate, |image| ctx.load_texture("sheet-view", image, TextureOptions::LINEAR)));
                }
                if let (Sheet::Launcher | Sheet::Arrange, Some(page)) = (sheet, self.launcher.as_mut()) {
                    facts.launcher = page.picture(&mut panel.pictures, |name, image| ctx.load_texture(name, image, TextureOptions::LINEAR));
                }
                if let (Sheet::Closing, Some(page)) = (sheet, self.closing_page.as_mut()) {
                    facts.closing.pictures = page.pictures(|image| ctx.load_texture("closing-effect", image, TextureOptions::LINEAR));
                }
                if sheet == Sheet::Pictures {
                    let ctx_ref = &ctx;
                    for item in &items {
                        let (panels::Look::Capture(n) | panels::Look::BigPicture(n)) = item.look else { continue };
                        let Some(loaded) = self.recents.tile(n) else { continue };
                        if let Some(image) = &loaded.image {
                            let name = loaded.key.to_string_lossy();
                            let id = if let Some(tex) = panel.pictures.get(name.as_ref()) {
                                tex.id()
                            } else {
                                let tex = ctx_ref.load_texture("recent", image.clone(), TextureOptions::LINEAR);
                                let id = tex.id();
                                panel.pictures.insert(name.into_owned(), tex);
                                id
                            };
                            facts.recent_pictures.push((n, id));
                        } else if let Some(id) = self.gallery_world_pictures.get(&loaded.world_id).filter(|_| loaded.session && !loaded.has_view) {
                            facts.recent_pictures.push((n, *id));
                        }
                    }
                    if let Some((crate::worlds::Picture::Shot { path, .. }, Some(image))) = &self.recents.big {
                        let name = format!("large {}", path.display()); // i18n: not shown (a key of the picture cache)
                        facts.opened_picture = Some(panel.pictures.entry(name).or_insert_with(|| ctx_ref.load_texture("large", image.clone(), TextureOptions::LINEAR)).id());
                    }
                }
                if let (Some((key, image)), Sheet::All) = (&self.art, sheet) {
                    let ctx_ref = &ctx;
                    facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx_ref.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                }
                if matches!(sheet, Sheet::AvatarGun | Sheet::PublicAvatars | Sheet::All) {
                    avatar_pictures_into(facts, sheet, &mut self.gun_pictures, &mut self.avatar_pictures, &mut self.widget_pictures, &self.backend, gun_chosen(snap), &ctx, &crate::overlay::PaintTextures::of(&ctx), ctx.input(|i| i.time));
                }
                // All tools' tile of the world's video: its picture, as the headset's worker pages have it (`native_paint_facts`).
                if sheet == Sheet::All {
                    if let Some(id) = self.stage.host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url)) {
                        let key = format!("world-video {id}"); // i18n: not shown (texture cache key)
                        if !panel.pictures.contains_key(&key) {
                            if let Some(image) = self.stage.host.image(&id) {
                                panel.pictures.insert(key.clone(), ctx.load_texture("world-video", image, TextureOptions::LINEAR));
                            }
                        }
                        facts.world_video_picture = panel.pictures.get(&key).map(|t| t.id());
                    }
                }
                let (hover, pressed) = (panel.hover, panel.pressed);
                if matches!(sheet, Sheet::Results | Sheet::VideoHistory) {
                    self.stage.host.dirty = false;
                }
                panel.items = items;
                panel.hover = self.sheet_pointer.and_then(|p| panels::hit(&panel.items, p)).or(hover);
                let hover = panel.hover;
                self.drawn.pass();
                let facts = facts_arc;
                let panel_items = &panel.items;
                let cur_scroll = match sheet {
                    Sheet::Social => ((self.facts.social.list_scroll.to_bits() as u64) << 32)
                        | (self.facts.social.talk_from_end.to_bits() as u64)
                        ^ (self.facts.gallery_scroll.to_bits() as u64).rotate_left(17),
                    _ => self.facts.gallery_scroll.to_bits() as u64,
                };
                let scroll_moved = self.last_gpu_scroll.is_some_and(|(s, prev)| s == sheet && prev != cur_scroll);
                self.last_gpu_scroll = Some((sheet, cur_scroll));
                let frame = self.stage.canvas.tessellate_frame(time, |p| panels::paint_sheet_with_items(p, sheet, &facts, panel_items, hover, pressed));
                let mut post = gpu_sheet::PostSpec::for_takeover(zoom, alpha, chosen.retro_color);
                post.skip_sig = scroll_moved;
                panel.painted = true;
                panel.again = false;
                panel.displayed = Some(facts.clone());
                panel.dirty = first;
                self.stage.presented = Some((self.stage.epoch, facts, time));
                self.stage.presented_facts_gen = self.facts_gen;
                self.stage.stale = false;
                self.stage.restore = false;
                Some((frame, post))
            }
        }
    }

    /// Desktop GPU path: paints small layered panels via `show_layered`, and tessellates `Zone::Takeover`
    /// straight to the DirectComposition D3D11 renderer via `render_sheet` (skipping CPU rasterization).
    #[cfg(windows)]
    pub(crate) fn paint_desktop_gpu(
        &mut self,
        snap: &Snapshot,
        takeover_alpha: u8,
        force_takeover: bool,
        mut show_layered: impl FnMut(&Panel, [u32; 4]),
        mut render_sheet: impl FnMut(&Canvas, crate::overlay::TessellatedFrame, &gpu_sheet::PostSpec) -> Result<bool, String>,
    ) -> Result<bool, String> {
        self.say_presented();
        for panel in &mut self.list {
            panel.acknowledged = None;
        }
        self.follow_tab();
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let live = !snap.settings.reduce_motion;
        self.paint_list_serial(time, live, false, &mut show_layered);
        let Some((frame, post)) = self.tessellate_takeover_gpu(snap, time, takeover_alpha, force_takeover) else {
            return Ok(false);
        };
        render_sheet(&self.stage.canvas, frame, &post)
    }

    /// VR GPU path: keeps non-sheet parts on the async worker (or serial fallback), and updates `SheetBack` + `Takeover`
    /// directly in `gpu`'s D3D11 render targets so SteamVR receives a GPU-composited texture with zero CPU pixel copies.
    /// Returns `Ok(Some((top, back_px)))` whenever either `SheetBack` or `Takeover` updated and needs composing to SteamVR.
    #[cfg(windows)]
    pub(crate) fn paint_vr_gpu(
        &mut self,
        snap: &Snapshot,
        top: u32,
        mut show_other: impl FnMut(&Panel, [u32; 4]),
        gpu: &mut gpu_sheet::GpuSheetRenderer,
    ) -> Result<Option<(u32, [u32; 2])>, String> {
        self.say_presented();
        for panel in &mut self.list {
            panel.acknowledged = None;
        }
        self.follow_tab();
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let live = !snap.settings.reduce_motion;
        if self.stage.async_pages {
            self.paint_async_non_sheet_parts(time, &mut show_other);
        } else {
            self.paint_list_serial(time, live, true, &mut show_other);
        }
        let Some(page_px) = self.takeover.as_ref().map(|p| p.px) else {
            return Ok(None);
        };
        let force_page = !gpu.has_page(page_px);
        let mut page_updated = false;
        if let Some((frame, post)) = self.tessellate_takeover_gpu(snap, time, 255, force_page) {
            page_updated = gpu.update_vr_page(&self.stage.canvas, frame, &post)?;
        }
        let mut back_updated = false;
        let mut back_px = None;
        if let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) {
            back_px = Some(back.px);
            let force_back = !gpu.has_back(back.px);
            if back.dirty || !back.painted || force_back {
                let first = !back.painted;
                back.dirty = false;
                let items_at = Instant::now();
                back.items = panels::items(back.zone, back.logical, &self.facts);
                crate::overlay::record_phase(4, items_at.elapsed());
                let pressed_act = back.pressed.and_then(|n| back.items.get(n)).map(|i| i.action);
                back.hover = self.header_pointer.and_then(|p| panels::hit(&back.items, p));
                back.pressed = pressed_act.and_then(|a| back.items.iter().position(|i| i.action == a));
                orbiters_ui::anim::set_live(back.canvas.ctx(), live);
                let (zone, size, hover, pressed) = (back.zone, back.logical, back.hover, back.pressed);
                let facts = &self.facts;
                let back_items = &back.items;
                self.drawn.pass();
                let frame = back.canvas.tessellate_frame(time, |p| panels::paint_with_items(p, zone, size, facts, back_items, hover, pressed));
                let back_post = gpu_sheet::PostSpec::plain(back.px[0] as f32 / back.logical.x, 255, self.facts.orbit.retro_color);
                back_updated = gpu.update_vr_back(&back.canvas, frame, &back_post)?;
                back.painted = true;
                back.again = false;
                back.displayed = Some(std::sync::Arc::new(self.facts.clone()));
                back.dirty = first;
            }
        }
        let Some(back_px) = back_px else {
            return Ok(None);
        };
        if (page_updated || back_updated) && gpu.has_back(back_px) && gpu.has_page(page_px) {
            Ok(Some((top, back_px)))
        } else {
            Ok(None)
        }
    }

    pub(super) fn paint_serial(&mut self, snap: &Snapshot, mut show: impl FnMut(&Panel, [u32; 4])) {
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let live = !snap.settings.reduce_motion;
        let threaded = self.stage.async_pages && self.takeover.is_some() && self.facts.sheet.is_some_and(|s| !matches!(s, Sheet::Worlds | Sheet::Menu));
        self.paint_list_serial(time, live, threaded, &mut show);
        let art = &self.art;
        if self.takeover.is_none() {
            return;
        }
        let sheet = self.facts.sheet;
        let stage = &mut self.stage;
        stage.worker_phases = Default::default();
        let panel = self.takeover.as_mut().expect("just looked");
        // The retro look chosen here draws N4N0's pages with N4N0's retro drawing, under its one colour: their pictures come plain, as the look draws them itself.
        let chosen = self.facts.orbit;
        let retro_here = chosen.theme == MenuLook::Retro;
        let retro_now = retro_here || snap.settings.n4n0.menu.look == MenuLook::Retro;
        if retro_now != stage.retro {
            stage.retro = retro_now;
            stage.host.dirty = true;
        }
        let skin_for = (chosen.accent, orbiters_i18n::language(), orbiters_ui::theme::generation());
        if skin_for != stage.skin_for {
            stage.skin_for = skin_for;
            stage.skin = page_skin(chosen.accent);
            stage.host.dirty = true;
        }
        stage.canvas.set_restyle_off(sheet == Some(Sheet::Menu) && !panels::states_sheet::on_states(&stage.host.menu));
        if let Some(frame) = stage.painter.take() {
            if frame.matches(stage.epoch, sheet, &self.facts.recent) {
                stage.presented = Some((stage.epoch, frame.facts.clone(), frame.time));
                for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) { back.dirty = true; }
                let copy_at = Instant::now();
                panel.shown_pixels = frame.pixels.clone();
                panel.items.clone_from(&frame.items);
                panel.hover = self.sheet_pointer.and_then(|p| panels::hit(&frame.items, p));
                let first = !panel.painted;
                panel.painted = true;
                panel.dirty |= first || frame.hover != panel.hover || frame.pressed != panel.pressed;
                crate::overlay::record_phase(3, copy_at.elapsed());
                show(panel, [0, 0, panel.px[0], panel.px[1]]);
                stage.worker_phases = frame.phases;
                stage.cache.retain(|f| f.sheet != frame.sheet);
                stage.cache.push(frame);
                let hold = pages_hold();
                while stage.cache.iter().map(|f| f.bytes()).sum::<usize>() > hold { stage.cache.remove(0); }
            }
        }
        if std::mem::take(&mut stage.restore) {
            if let Some(frame) = stage.cache.iter().find(|f| Some(f.sheet) == sheet && f.facts.recent == self.facts.recent) {
                stage.presented = Some((stage.epoch, frame.facts.clone(), frame.time));
                for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) { back.dirty = true; }
                let copy_at = Instant::now();
                panel.shown_pixels = frame.pixels.clone();
                panel.items.clone_from(&frame.items);
                panel.hover = self.sheet_pointer.and_then(|p| panels::hit(&frame.items, p));
                panel.painted = true;
                crate::overlay::record_phase(3, copy_at.elapsed());
                show(panel, [0, 0, panel.px[0], panel.px[1]]);
            }
        }
        // A cold page has no hit targets until its first picture arrives. Never leave A's pixels
        // beneath B's header while the worker paints B. A visited page was restored above.
        if threaded && stage.presented.as_ref().is_none_or(|(epoch, _, _)| *epoch != stage.epoch) {
            let copy_at = Instant::now();
            panel.out.fill(0);
            panel.items.clear();
            panel.hover = None;
            panel.pressed = None;
            panel.painted = false;
            panel.dirty = true;
            stage.presented = Some((stage.epoch, std::sync::Arc::new(self.facts.clone()), time));
            for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) { back.dirty = true; }
            crate::overlay::record_phase(3, copy_at.elapsed());
            show(panel, [0, 0, panel.px[0], panel.px[1]]);
        }
        match sheet {
            Some(Sheet::Worlds) => {
                if let Some(worlds) = stage.worlds.as_mut() {
                    if worlds.wants_paint() || !panel.painted {
                        self.drawn.pass();
                        worlds.paint(&mut stage.canvas);
                        stage.canvas_to(panel, &mut show);
                    }
                }
            }
            Some(Sheet::Menu) => {
                let animating = stage.host.menu.listening || stage.host.menu.popping().is_some();
                if stage.host.dirty || animating || !panel.painted {
                    stage.host.dirty = false;
                    let (hover, pressed, retro) = (panel.hover, panel.pressed, stage.retro);
                    let host = &stage.host;
                    let picture = |id: &str| -> Option<TextureId> { host.picture(id, retro && !retro_here) };
                    let view = View { menu: &host.menu, hover, pressed, picture: &picture, time, skin: &stage.skin };
                    let hide_keyboard = self.facts.no_page_keys();
                    let field_focused = !hide_keyboard || self.menu_typing;
                    self.drawn.pass();
                    stage.canvas.paint(time, |p| {
                        draw_menu_sheet(p, &view, &self.facts, retro, hide_keyboard, field_focused);
                    });
                    stage.canvas_to(panel, &mut show);
                }
            }
            Some(sheet) => {
                if panel.dirty || (stage.async_pages && stage.remote_pictures.loading()) {
                    let first = !panel.painted;
                    panel.dirty = false;
                    let items_at = Instant::now();
                    let items = panels::sheet_items(sheet, &self.facts);
                    crate::overlay::record_phase(4, items_at.elapsed());
                    let ctx = if stage.async_pages { stage.painter.ctx.clone() } else { stage.canvas.ctx().clone() };
                    let mut facts = self.facts.clone();
                    if let (Sheet::Problem, Some(shot)) = (sheet, self.problem.board.shot()) {
                        let key = format!("problem {}", shot.id); // i18n: not shown (a key of the picture cache)
                        facts.problem.picture = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key, shot.image.clone(), TextureOptions::LINEAR)).id());
                    }
                    if matches!(sheet, Sheet::Social | Sheet::All) {
                        let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                        social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, sheet == Sheet::Social, false, sheet == Sheet::All);
                    }
                    if let (Sheet::Social, Some((key, image))) = (sheet, &self.social_thumb) {
                        let id = panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key.clone(), image.clone(), TextureOptions::LINEAR)).id();
                        facts.social.attached_picture = Some((id, image.size));
                    }
                    if sheet == Sheet::All {
                        // What All tools' large tiles hold, for real.
                        let (captures, any) = self.recents.newest();
                        let ctx = &ctx;
                        let texture = |i: usize, panel: &mut Panel| -> Option<TextureId> {
                            let loaded = self.recents.loaded.get(i)?;
                            let image = loaded.image.as_ref()?;
                            let name = loaded.key.to_string_lossy().to_string();
                            Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id())
                        };
                        let shown: Vec<(TextureId, String)> = captures.into_iter().filter_map(|i| Some((texture(i, panel)?, self.recents.loaded.get(i)?.title.clone()))).collect();
                        facts.hero_capture_names = shown.iter().map(|s| s.1.clone()).collect();
                        facts.hero_captures = shown.into_iter().map(|s| s.0).collect();
                        facts.hero_picture = any.and_then(|i| texture(i, panel));
                    }
                    if let Some(clip) = &mut self.clip { clip.paint(&mut facts, |img| ctx.load_texture("sheet-clip", img, TextureOptions::LINEAR)); }
                    if let Some(view) = &self.sheet_view {
                        facts.opened_view = Some(opened_view(view, &mut self.view_frame, &mut self.view_texture, &mut self.view_plate, |image| ctx.load_texture("sheet-view", image, TextureOptions::LINEAR)));
                    }
                    if let (Sheet::Launcher | Sheet::Arrange, Some(page)) = (sheet, self.launcher.as_mut()) {
                        facts.launcher = page.picture(&mut panel.pictures, |name, image| ctx.load_texture(name, image, TextureOptions::LINEAR));
                    }
                    if let (Sheet::Closing, Some(page)) = (sheet, self.closing_page.as_mut()) {
                        facts.closing.pictures = page.pictures(|image| ctx.load_texture("closing-effect", image, TextureOptions::LINEAR));
                    }
                    if sheet == Sheet::Pictures {
                        let ctx = &ctx;
                        for item in &items {
                            let (panels::Look::Capture(n) | panels::Look::BigPicture(n)) = item.look else { continue };
                            let Some(loaded) = self.recents.tile(n) else { continue };
                            if let Some(image) = &loaded.image {
                                let name = loaded.key.to_string_lossy().to_string();
                                let id = panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id();
                                facts.recent_pictures.push((n, id));
                            } else if let Some(id) = self.gallery_world_pictures.get(&loaded.world_id).filter(|_| loaded.session && !loaded.has_view) {
                                facts.recent_pictures.push((n, *id));
                            }
                        }
                        if let Some((crate::worlds::Picture::Shot { path, .. }, Some(image))) = &self.recents.big {
                            let name = format!("large {}", path.display()); // i18n: not shown (a key of the picture cache)
                            facts.opened_picture = Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("large", image.clone(), TextureOptions::LINEAR)).id());
                        }
                    }
                    if let (Some((key, image)), Sheet::All) = (art, sheet) {
                        let ctx = &ctx;
                        facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                    }
                    // The avatar gun's and Public Avatars' avatars in view: their pictures (the headset's pages ask the same way, batch 1205).
                    avatar_pictures_into(&mut facts, sheet, &mut self.gun_pictures, &mut self.avatar_pictures, &mut self.widget_pictures, &self.backend, gun_chosen(snap), &ctx, &crate::overlay::PaintTextures::of(&ctx), ctx.input(|i| i.time));
                    let (hover, pressed) = (panel.hover, panel.pressed);
                    // Results and VideoHistory captured the current host data; later arrivals set this flag again.
                    if matches!(sheet, Sheet::Results | Sheet::VideoHistory) { stage.host.dirty = false; }
                    if stage.async_pages {
                        if let Some(worlds) = stage.worlds.as_mut() {
                            for visit in &mut facts.worlds_visited {
                                visit.picture = worlds.world_thumbnail_source(&visit.world_id).and_then(|p| stage.remote_pictures.get(&ctx, &p)).map(|t| t.id());
                            }
                            for (n, id) in &mut facts.recent_pictures {
                                if let Some(loaded) = self.recents.tile(*n).filter(|r| r.image.is_none()) {
                                    *id = egui::TextureId::User(u64::MAX);
                                    if let Some(source) = worlds.world_thumbnail_source(&loaded.world_id) {
                                        *id = stage.remote_pictures.get(&ctx, &source).map(|t| t.id()).unwrap_or(egui::TextureId::User(u64::MAX));
                                    }
                                }
                            }
                        }
                        let video = stage.host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url));
                        let video_key = video.as_ref().map(|id| format!("world-video {id}")); // i18n: not shown (texture cache key)
                        panel.pictures.retain(|key, _| !key.starts_with("world-video ") || video_key.as_ref() == Some(key));
                        facts.world_video_picture = None;
                        if sheet == Sheet::All {
                            facts.world_video_picture = video.zip(video_key).and_then(|(id, key)| {
                                if let Some(texture) = panel.pictures.get(&key) { return Some(texture.id()); }
                                let image = stage.host.image(&id)?;
                                let texture = ctx.load_texture("world-video", image, TextureOptions::LINEAR);
                                let id = texture.id();
                                panel.pictures.insert(key, texture);
                                Some(id)
                            });
                        }
                        facts.recent_pictures.retain(|(_, id)| *id != egui::TextureId::User(u64::MAX));
                        let visible = panels::videos_shown(facts.gallery_scroll);
                        let video_keys: std::collections::HashSet<String> = stage.host.menu.results.iter().skip(visible.start).take(visible.len()).map(|r| format!("video {}", r.id)).collect(); // i18n: not shown (texture cache keys)
                        panel.pictures.retain(|key, _| !key.starts_with("video ") || video_keys.contains(key));
                        for (i, (tile, result)) in facts.videos.iter_mut().zip(&stage.host.menu.results).enumerate() {
                            if !visible.contains(&i) { tile.picture = None; continue; }
                            tile.picture = stage.host.image(&result.id).map(|image| panel.pictures.entry(format!("video {}", result.id)).or_insert_with(|| ctx.load_texture("video", image, TextureOptions::LINEAR)).id()); // i18n: not shown (texture cache keys)
                        }
                        self.drawn.pass();
                        stage.painter.submit(page_painter::Request { px: stage.px, epoch: stage.epoch, sheet, facts: std::sync::Arc::new(facts), hover, pressed, time, language: orbiters_i18n::language(), scene: page_painter::Scene::Native, header: None, top: None, pointer: self.sheet_pointer });
                    } else {
                        panel.items = items;
                        self.drawn.pass();
                        let panel_items = &panel.items;
                        stage.canvas.paint(time, |p| panels::paint_sheet_with_items(p, sheet, &facts, panel_items, hover, pressed));
                        stage.canvas_to(panel, &mut show);
                        // What a press on the Ask page answers: the picture's, as the worker's pages have it.
                        panel.displayed = (sheet == Sheet::Social).then(|| std::sync::Arc::new(facts));
                        panel.dirty = first;
                    }
                }
            }
            None => {}
        }
        if threaded {
            let (_, facts, shown_at) = stage.presented.as_ref().expect("a page snapshot");
            for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack && p.dirty) {
                let pressed = back.pressed.and_then(|n| back.items.get(n)).map(|i| i.action);
                let items_at = Instant::now();
                back.items = panels::items(back.zone, back.logical, facts);
                crate::overlay::record_phase(4, items_at.elapsed());
                back.hover = self.header_pointer.and_then(|p| panels::hit(&back.items, p));
                back.pressed = pressed.and_then(|a| back.items.iter().position(|i| i.action == a));
                orbiters_ui::anim::set_live(back.canvas.ctx(), live);
                self.drawn.pass();
                let back_items = &back.items;
                back.canvas.paint(*shown_at, |p| panels::paint_with_items(p, back.zone, back.logical, facts, back_items, back.hover, back.pressed));
                if let Some(changed) = back.take_picture() { back.painted = true; show(back, changed); }
                back.dirty = false;
            }
        }
    }
}
