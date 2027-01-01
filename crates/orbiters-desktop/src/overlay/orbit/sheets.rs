//! Sheet navigation, scrolling, 3D worlds relay, stick handling, and camera-tool state.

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

/// How long an engine started because a laser was on a code in the view waits for its press.
const AHEAD_FOR: Duration = Duration::from_secs(12);

impl Panels {
    /// The sheet's page to be drawn again (something on it changed).
    pub(super) fn dirty_takeover(&mut self) {
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
        }
    }

    /// Public Avatars' list back to its top (another search, another filter).
    pub(super) fn avatars_to_top(&mut self) {
        self.facts.gallery_scroll = 0.0;
        self.gallery_to = 0.0;
        self.throw = 0.0;
        self.dirty_takeover();
    }

    pub(super) fn open_sheet(&mut self, sheet: Sheet, title: &str, snap: &Snapshot) {
        let Some(place) = self.takeover_place else { return };
        // Any explicit request to open an Orbiters page leaves hidden mode and counts as Show.
        if self.hidden || self.peek {
            self.set_hidden(false);
        }
        // N4N0's conversation in Social is the old Ask page (batch 1202): the service hears it open and close.
        let ask_enter = sheet == Sheet::Social && self.social.open == panels::SocialKey::N4n0 && !self.ask_open;
        if self.ask_open && !(sheet == Sheet::Social && self.social.open == panels::SocialKey::N4n0) { self.stop_talking(); }
        self.stop_clip();
        self.keep_screen();
        // Choosing a picture for Social's message ends with any other screen (Back from it included): Pictures opened later is the gallery again.
        if sheet != Sheet::Pictures {
            self.social_picking = false;
        }
        // A star's list is of the page it was opened on.
        self.favorite_choice = None;
        self.size_stage(&place);
        if self.worlds_here && self.stage.worlds.is_none() {
            self.stage.worlds = Some(Worlds::alone_with_textures(self.stage.canvas.ctx().clone(), self.stage.canvas.textures.clone()));
            self.stage.worlds.as_mut().unwrap().snapshot_mode(self.stage.async_pages);
            self.stage.worlds.as_mut().unwrap().set_keys_apart(self.facts.keys_apart);
        }
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.navigation = None;
        self.stage.restore = true;
        let prev_sheet = self.facts.sheet;
        self.facts.sheet = Some(sheet);
        // Best look: the background plays its opening as a page opens.
        ground::replay();
        if crate::controller::vrchat_cache::HERE {
            if snap.quick_clean.state == crate::parts::quick_clean::State::Unknown && !self.free_space_measure_asked && !cfg!(test) {
                self.free_space_measure_asked = true;
                self.backend.quick_clean(crate::parts::quick_clean::Ask::Measure);
            }
            self.refresh_free_space_bytes(snap);
        }
        if [Sheet::FreeSpace, Sheet::Problem].into_iter().any(|s| (prev_sheet == Some(s)) != (sheet == s)) {
            for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetCorner) {
                panel.dirty = true;
            }
        }
        if sheet == Sheet::Menu {
            self.menu_typing = true;
        }
        if sheet != Sheet::PublicAvatars {
            self.avatars_typing = false;
        }
        if sheet != Sheet::Problem {
            self.problem.leave();
        }
        if ask_enter {
            // Hands-free only when the person asked to talk to N4N0 (its Talk, N4N0 chosen): Social opening where N4N0's
            // conversation was already up is no such request, and listens to nothing (batch 1228 N3).
            let quiet = !std::mem::take(&mut self.ask_asked);
            self.backend.n4n0(N4n0Command::AskPage { open: true, quiet });
            self.ask_open = true;
        }
        self.ask_asked = false;
        self.facts.sheet_title = title.to_string();
        // As it was left, whichever way this comes back to it.
        let kept = self.kept.get(&(sheet, title.to_string())).copied().unwrap_or_default();
        self.facts.gallery_scroll = kept.scroll;
        self.gallery_to = kept.scroll;
        self.throw = 0.0;
        self.facts.opened = None;
        self.facts.view_full = false;
        self.recents.big = None;
        // What was taken since shows when it opens.
        if sheet == Sheet::Pictures {

            if let Some(n) = kept.opened {
                self.open_tile(n, snap);
            }
        }
        if self.takeover.is_none() {
            let live = !snap.settings.reduce_motion;
            let middle = self.back_place.map_or(place.rect.center(), |back| back.rect.center());
            let mut page = self.part(place, 0, live);
            // Opened by a press: the sheet comes out of the tile or the button pressed. Its own parts take the page's spring as they join it (`sync`).
            if let Some(from) = self.pressed_at.filter(|_| live) {
                page.appear = Appear::out_of(from, middle);
            }
            self.takeover = Some(page);
        }
        self.stage.host.dirty = true;
        // All tools says where you were lately, and shows what the world's player has.
        if sheet == Sheet::All {
            let host = &mut self.stage.host;
            let picture = host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url));
            host.effects(vec![Effect::Instances], snap, &self.backend);
            if let Some(id) = picture {
                host.effects(vec![Effect::Thumbnails(vec![id])], snap, &self.backend);
            }
        }
        if sheet == Sheet::Instances {
            let host = &mut self.stage.host;
            host.effects(vec![Effect::Instances], snap, &self.backend);
            // The worlds' stars: the VRChat account's favorites (read at most once a minute), and only what is pressed from now on is said.
            self.favorite_said = snap.world_favorites.said.as_ref().map(|s| s.id);
            self.backend.world_favorites_read();
        }
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
            panel.hover = None;
            if self.stage.async_pages { panel.items.clear(); } else { panel.items = panels::sheet_items(sheet, &self.facts); }
        }
        for panel in &mut self.list {
            panel.dirty = true;
        }
        self.stage.canvas.invalidate();
    }

    /// The sheet's page drawn at the size of `place`: its canvas of that many pixels from now on (its interface, the textures it already sent and all that its pages
    /// hold, kept), and what was painted at another size let go. A canvas made anew with the old interface lacked those textures, which an interface sends once: back
    /// at a size it had drawn at before (no new fonts to send), the page was painted with nothing on it (L-fullscreen-resize).
    pub(super) fn size_stage(&mut self, place: &Placed) {
        let size = place.rect.size() * self.effective_sharp();
        let px = [size.x.round() as u32, size.y.round() as u32];
        if self.stage.px != px {
            self.stage.canvas.resize(px[0], px[1], px[0] as f32 / layout::WIDTH as f32);
            self.stage.px = px; self.stage.cache.clear(); self.stage.presented = None; self.stage.presented_scene = None;
        }
    }

    /// The page up goes where the sheet goes now ([`Panels::takeover_place`]). On the desktop that place follows VRChat's window: in full screen, maximised, dragged
    /// to another size or onto another screen, the page's head (a part like the others) followed at once, and the page itself stayed at the size and place it was
    /// opened at, drawn small in a corner with the new head over an empty body (Enzo, 2026-11-15, L-fullscreen-resize). Moved, it only moves; of another size, it is
    /// drawn again at that size, from what it holds (the page, its scroll, the world chosen, what is open on it), and shows only once that picture is there, in the
    /// same turn as its new head: never at the old size over the new layout.
    pub(super) fn follow_page_place(&mut self) {
        let sharp = self.effective_sharp();
        let (Some(place), Some(page)) = (self.takeover_place, self.takeover.as_mut()) else { return };
        if page.placed == place && page.fits(&place, sharp) {
            return;
        }
        if page.fits(&place, sharp) {
            page.placed = place;
            return;
        }
        let mut fresh = Panel::new(place, sharp, 0, false);
        // Its pictures' textures are the stage's, which stays: nothing is loaded again.
        fresh.pictures = std::mem::take(&mut page.pictures);
        fresh.shown = page.shown;
        self.takeover = Some(fresh);
        self.size_stage(&place);
        // What was being painted, or kept, at the old size is not shown.
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.restore = true;
        self.stage.stale = false;
        self.stage.host.dirty = true;
        self.stage.canvas.invalidate();
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.repaint();
        }
        for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
            back.dirty = true;
        }
    }

    /// What is being said ends with its page: nobody should be listened to with no sign of it.
    pub(super) fn stop_talking(&mut self) {
        if std::mem::take(&mut self.ask_open) { self.backend.n4n0(N4n0Command::AskPage { open: false, quiet: false }); }
        if std::mem::take(&mut self.talking) {
            // The press held as the person saw it: another one's sentence goes on (verify4-r21 P9).
            let press = self.ask_press.take().or(self.facts.talk_press);
            self.backend.n4n0(N4n0Command::Talk { down: false, stamp: None, press });
        }
    }

    /// What a press in a list turned out to press, now it was let go without moving: once, whether a menu is still up or not.
    pub fn run_pending(&mut self, snap: &Snapshot) {
        while let Some((action, facts)) = self.earned.pop_front() {
            let current = std::mem::replace(&mut self.pressed_facts, facts);
            crate::usage::press(&usage_name(&action));
            self.act(action, snap, &mut Pressed::default());
            self.pressed_facts = current;
        }
        if let Some(action) = self.pressed_late.take() {
            crate::usage::press(&usage_name(&action));
            self.act(action, snap, &mut Pressed::default());
            self.pressed_facts = None;
        }
    }

    /// The action a let-go earned and not yet run goes to the queue with its facts, before a new press or let-go takes their place.
    pub(super) fn keep_earned(&mut self) {
        if let Some(action) = self.pressed_late.take() {
            self.earned.push_back((action, self.pressed_facts.take()));
        }
    }

    pub(super) fn close_sheet(&mut self) {
        self.deleting_state = None;
        self.stop_clip();
        // A menu page on the sheet no longer shows: the scanner and the friends it held are let go (MENU-8).
        if matches!(self.facts.sheet, Some(Sheet::Menu | Sheet::Results)) {
            self.stage.host.let_go(&self.backend);
        }
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.navigation = None;
        self.stage.stale = false;
        // What a let-go already earned stays to run once (verify-vr); a hold not let go ends.
        self.drag = None;
        self.favorite_choice = None;
        self.stop_talking();
        self.keep_screen();
        self.trail.clear();
        if let Some(page) = self.takeover.take() {
            self.rest(page);
        }
        self.facts.sheet = None;
        self.facts.sheet_title.clear();
        let (stay, leave): (Vec<Panel>, Vec<Panel>) = std::mem::take(&mut self.list).into_iter().partition(|p| !matches!(p.zone, Zone::SheetBack | Zone::SheetHint | Zone::SheetCorner));
        self.list = stay;
        for panel in leave {
            self.rest(panel);
        }
        for panel in &mut self.list {
            panel.dirty = true;
        }
        self.menu_typing = false;
        self.avatars_typing = false;
        self.social.typing = false;
        self.problem.leave();
    }

    /// What opens a screen of the sheet, for the way back. What brought them there is what brings them back: everything else about it is kept by [`Panels::keep_screen`].
    pub(super) fn opens_a_screen(action: Action) -> bool {
        matches!(action, Action::Worlds | Action::Launcher | Action::ArrangeTools | Action::WidgetWorld(_) | Action::All | Action::Pictures | Action::Talk | Action::Settings | Action::Page(_) | Action::WorldInfo(_) | Action::SocialWorld(..) | Action::VideoHistory | Action::AvatarGun | Action::PublicAvatars | Action::Social | Action::SocialOpen(_))
    }

    /// Before leaving a screen, or showing another of the same name: what it has.
    pub(super) fn keep_screen(&mut self) {
        let Some(sheet) = self.facts.sheet else { return };
        let page = matches!(sheet, Sheet::Menu | Sheet::Results).then_some(self.stage.host.menu.page);
        self.kept.insert((sheet, self.facts.sheet_title.clone()), Kept { scroll: self.gallery_to, opened: self.facts.opened });
        if let Some(page) = page {
            self.kept_pages.insert(self.facts.sheet_title.clone(), page);
        }
    }

    /// The head's Back: to the last screen, or within this one when it went further. Enzo: "a consistent back button on every page that will take us to the last screen".
    pub(super) fn go_back(&mut self, snap: &Snapshot, out: &mut Pressed) {
        // Within what shows, first: a star's list over the page.
        if self.favorite_choice.take().is_some() {
            self.dirty_takeover();
            return;
        }
        if self.facts.opened.is_some() {
            self.act(Action::PictureBack, snap, out);
            return;
        }
        match self.facts.sheet {
            Some(Sheet::Menu | Sheet::Results) if self.page_root.is_some_and(|root| root != self.stage.host.menu.page) => {
                let host = &mut self.stage.host;
                let effects = host.press(Target::Back);
                host.effects(effects, snap, &self.backend);
                return;
            }
            Some(Sheet::Worlds) => {
                if self.stage.worlds.as_mut().is_some_and(|w| w.back_within()) {
                    return;
                }
            }
            _ => {}
        }
        // The screen before, as it was left; one that cannot show now (Worlds in 3D gone, Ask N4N0 switched off) or is this very one is passed over.
        // Only with none before does the page close.
        let here = self.screen();
        self.going_back = true;
        while let Some(screen) = self.trail.pop() {
            self.act(screen, snap, out);
            if self.screen().is_some_and(|now| Some(&now) != here.as_ref()) {
                break;
            }
        }
        self.going_back = false;
        if self.screen() == here {
            self.close_sheet();
        }
        self.navigated = true;
    }

    /// A page of N4N0's menu on the sheet, as it was left, or from its Home as the menu starts there.
    /// Share to … for the 3D picture of folder `dir`, from its tile (batch 1201 B): N4N0's History on the sheet, then its friends to
    /// choose as soon as History lists it ([`orbiters_n4n0_core::menu::Menu::share_folder`]). Nothing goes before the person's Share.
    pub(super) fn share_capture(&mut self, dir: &std::path::Path, snap: &Snapshot) {
        self.open_page(Target::History, snap);
        let folder = dir.to_string_lossy().into_owned();
        let host = &mut self.stage.host;
        let effects = host.menu.share_folder(&folder);
        host.effects(effects, snap, &self.backend);
        host.dirty = true;
    }

    /// Share to … for the gallery's tile `n`, a photo or a capture however old: its friends to choose at once. Nothing goes before the person's Share.
    pub(super) fn share_tile(&mut self, n: usize, snap: &Snapshot) {
        use orbiters_n4n0_core::captures::{CapturePhase, CaptureRow};
        let Some(recent) = self.recents.tile(n).filter(|r| panels::can_share(r.kind())) else { return };
        let item = CaptureRow {
            key: recent.key.to_string_lossy().into_owned(),
            world: shown_title(&recent.title),
            taken: recent.taken,
            phase: if recent.kind() == panels::RecentKind::NoView { CapturePhase::NoView } else { CapturePhase::Ready },
            ..Default::default()
        };
        self.open_page(Target::History, snap);
        let host = &mut self.stage.host;
        let effects = host.menu.share_item(item);
        host.effects(effects, snap, &self.backend);
        host.dirty = true;
    }

    /// The page of the world `id`, on the Worlds sheet; `join`: on its Join page, its instances read.
    pub(super) fn open_world_sheet(&mut self, id: &str, name: &str, join: bool, snap: &Snapshot) {
        self.open_sheet(Sheet::Worlds, mark("Worlds in 3D"), snap);
        let first = !self.worlds_opened;
        self.worlds_opened = true;
        let layout = self.stage.host.menu.layout;
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.set_moves(!snap.settings.reduce_motion);
            if first {
                worlds.open_panel(layout);
            } else {
                worlds.come_back(layout);
            }
            worlds.open_world(id, name);
            if join {
                worlds.open_join(id);
            }
        }
    }

    /// What the pane beside a small 3D view asked for, or the card of a picture just taken: the menu that just opened is on it.
    pub(super) fn open_pane_ask(&mut self, ask: crate::overlay::worlds::PaneAsk, snap: &Snapshot) {
        use crate::overlay::worlds::PaneAsk;
        match ask {
            PaneAsk::World { id, name, join } => self.open_world_sheet(&id, &name, join, snap),
            PaneAsk::Share(dir) => self.share_capture(&dir, snap),
        }
    }

    /// The 3D of the capture in folder `dir`, asked for from VR (batch 1235): now, once the person leaves VR, or not.
    pub(super) fn make_3d(&mut self, dir: std::path::PathBuf, make: panels::Make, snap: &Snapshot) {
        use crate::state::MakeWhen;
        // As the waiting line and the run under way name it.
        let running = snap.reconstruction.as_ref().map(|j| &j.session_dir).filter(|d| d.file_name() == dir.file_name());
        let dir = running.or_else(|| snap.reconstruct_queue.iter().find(|d| d.file_name() == dir.file_name())).cloned().unwrap_or(dir);
        match make {
            // Already there: its button only says so.
            panels::Make::Away(_) if snap.away(&dir).is_some() => {}
            panels::Make::Away(key) => {
                if let Some(device) = snap.computer_of(key) {
                    self.backend.reconstruct_on(dir, Some(device));
                }
            }
            panels::Make::Now => self.backend.reconstruct_when(dir, MakeWhen::Now),
            panels::Make::AfterVr => self.backend.reconstruct_when(dir, MakeWhen::AfterVr),
            panels::Make::Stop if running.is_some() => self.backend.stop_reconstruction(),
            panels::Make::Stop => self.backend.unqueue_reconstruction(dir),
        }
    }

    /// The VR sandbox's `type <words>` (batch 1213): a search on N4N0's YouTube page as its keyboard's letters then Search ask
    /// for it, only while a page of the menu is up. Whether a search was asked.
    pub(in crate::overlay) fn sandbox_search(&mut self, words: &str, snap: &Snapshot) -> bool {
        if self.facts.sheet != Some(Sheet::Menu) {
            return false;
        }
        let host = &mut self.stage.host;
        let effects = host.menu.search_for(words);
        let asked = !effects.is_empty();
        host.effects(effects, snap, &self.backend);
        host.dirty = true;
        asked
    }

    /// VR settings' page where one chooses which of VRChat's menus N4N0 is round is up.
    pub(super) fn chooses_menus(&self) -> bool {
        self.facts.sheet == Some(Sheet::Tracking) && self.space_page == panels::SpacePage::Shows
    }

    /// That page, as it is if it is up already.
    pub(super) fn open_menus_choice(&mut self, snap: &Snapshot) {
        if !self.chooses_menus() {
            self.open_page(Target::Tracking, snap);
            self.space_page = panels::SpacePage::Shows;
        }
    }

    pub(super) fn open_page(&mut self, target: Target, snap: &Snapshot) {
        let title = page_title(target);
        // Where the person was has a sheet of its own here, on the menu's own list and invites. Smoothing has too: its
        // page on the menu has the avatar screen's fixed choices, and here there is room for sliders in milliseconds.
        if target == Target::Instances {
            self.open_sheet(Sheet::Instances, mark("Instances"), snap);
        } else if target == Target::Microphones {
            self.open_sheet(Sheet::Mics, title, snap);
            self.mic_meters.get_or_insert_with(crate::audio_devices::Meters::start);
            return;
        } else if target == Target::Tracking {
            // (Of the VR settings only where N4N0 shows does something in a Mac's headset.)
            self.space_page = if self.mac_headset { panels::SpacePage::Shows } else { Default::default() };
            self.open_sheet(Sheet::Tracking, title, snap);
        } else {
            self.open_sheet(Sheet::Menu, title, snap);
            if target == Target::YouTube {
                self.history.look_now();
                self.history_asked = None;
            }
        }
        let kept = self.kept_pages.get(title).copied();
        let host = &mut self.stage.host;
        // What the page left held is let go (MENU-8: the scanner of a QR code sheet left for another page).
        let effects = host.menu.close();
        host.effects(effects, snap, &self.backend);
        host.open(snap);
        // Its own way back is the sheet's head.
        host.menu.back_on_the_sheet = true;
        // The scanner's camera starts with a press, and what shows of a home is no place to come back to.
        match kept.filter(|page| !matches!(page, Page::Home | Page::More | Page::Qr) && target != Target::Qr) {
            Some(page) => {
                let effects = host.press(target);
                host.effects(effects, snap, &self.backend);
                self.page_root = Some(host.menu.page);
                host.menu.page = page;
                host.dirty = true;
            }
            None => {
                let effects = host.press(target);
                host.effects(effects, snap, &self.backend);
                self.page_root = Some(host.menu.page);
            }
        }
    }

    /// Follows the service's state: the parts' facts, recent captures, what is on the sheet.
    /// What stopped a 3D picture: said whether a menu is up or not, as with the camera open none can be.
    pub fn follow_note(&mut self, snap: &Snapshot) {
        let now = Instant::now();
        self.follow_drop(snap, now);
        let mut said = self.note.follow(&snap.n4n0.photo_note, now);
        // Several VRChats on this computer: the camera to open is the one pictures are taken in, named.
        if let (Some(Some((title, _))), Some(target)) = (said.as_mut(), snap.vrchat.several_target()) {
            if title.as_str() == tr("Open VRChat's camera first") {
                *title = tr!("Open the camera in {who}'s VRChat first", who = crate::controller::vrchats::who(target));
            }
        }
        // The flight's end, which nothing else says: the camera just stops.
        let flying = snap.capture.photo_3d && !matches!(snap.capture.state, CaptureState::Idle);
        if self.was_flying && !flying {
            // Only a picture of people asks the person to stay still: one of the world is taken without them.
            let moved = self.stillness.take().filter(|_| self.facts.picture_mode == Some(orbiters_n4n0_core::menu::PhotoMode::People));
            said = Some(Some(flight_words(snap.capture.error.as_deref(), snap.capture.saved, snap.capture.no_strip, moved)));
            self.note.until = Some(now + NOTE_FOR);
        }
        self.was_flying = flying;
        // A video asked for from these panels that could not record: why, where it was asked (the window's message is out of a headset's sight).
        if self.video_refused_seen.replace(snap.video_refused.n).is_some_and(|n| n != snap.video_refused.n) && self.video_asked.take().is_some_and(|at| now.duration_since(at) < VIDEO_ASKED_FOR) {
            said = Some(Some((tr("Video not recorded").to_string(), snap.video_refused.why.clone())));
            self.note.until = Some(now + NOTE_FOR);
        }
        if let Some(note) = said {
            self.facts.note = note;
            for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                panel.dirty = true;
            }
        }
    }

    /// The mouse's wheel, in notches, up positive: moves the sheet's list, when it has one. At its end it gives a little.
    pub fn wheel(&mut self, notches: f32) {
        if self.facts.sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.wheel_alone(notches);
            }
        }
        if let (Some(view), Some(_)) = (&self.sheet_view, self.facts.opened) {
            view.zoom(notches);
        }
        if let Some(sheet) = self.facts.sheet.filter(|_| self.facts.opened.is_none() && self.facts.sheet != Some(Sheet::Worlds)) {
            let max = panels::max_scroll(sheet, &self.facts);
            // A throw under way gives way: the wheel's place is from where the list is now (verification of b1208, W2).
            self.throw = 0.0;
            let (to, kick) = list_scroll::wheel(self.gallery_to, notches, max, self.elastic, |to| panels::snap_scroll(sheet, &self.facts, to));
            self.gallery_to = to;
            self.wheel_bounce = kick.unwrap_or(0.0);
        }
    }

    /// A trackpad's pinch, `by` times nearer: the capture in 3D on the sheet.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn pinch(&mut self, by: f32) {
        if let (Some(view), Some(_)) = (&self.sheet_view, self.facts.opened) {
            view.pinch(by);
        }
    }

    /// The capture drawn straight to the screen under the page, and where on the page it is, in the page's units (its corners' radius too): for the page's window to
    /// lay its layer there.
    #[cfg(target_os = "macos")]
    pub fn live_view(&self) -> Option<(&sheet_view::SheetView, egui::Rect, f32)> {
        let view = self.sheet_view.as_ref().filter(|_| self.facts.opened.is_some() && self.facts.sheet == Some(Sheet::Pictures))?;
        view.layer()?;
        Some((view, panels::live_place(&self.facts), panels::STAGE_ROUND))
    }

    /// The page's size in its own units.
    #[cfg(target_os = "macos")]
    pub fn takeover_units(&self) -> Option<Vec2> {
        self.takeover.as_ref().map(|page| page.logical)
    }

    /// A trackpad's scroll, by `by` of the page's units (the fingers' own way: down shows what is above): the list goes with the fingers one to one, then with macOS's own
    /// momentum, and nothing of ours on top (no steps, no easing, no rows to come to rest on), as a page in Safari. Fingers laid on it again stop it where it is. Past its ends it
    /// gives as Apple's rubber band does, and let go there, or carried into an end by the momentum, it goes past in proportion to its speed and springs back, the rest of the
    /// momentum ignored ([`elastic`]). A mouse's wheel keeps [`Panels::wheel`]'s steps; this is what a Mac's trackpad gives (Windows gives notches). No part of a page scrolls
    /// sideways: what the fingers do across is nothing.
    /// What took it, or why nothing did ([`elastic::Intake`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn scroll_precise(&mut self, by: Vec2, how: Scrolled, now: Instant) -> Took {
        if self.trackpad_sheet != self.facts.sheet {
            self.scroller.forget();
            self.trackpad_sheet = self.facts.sheet;
        }
        let Some(sheet) = self.facts.sheet else { return Took::Dropped(Dropped::NoPage) };
        if sheet == Sheet::Worlds {
            return self.stage.worlds.as_mut().map_or(Took::Dropped(Dropped::PageDoesNotScroll), |worlds| Took::By(worlds.scroll_points(by.y, how, now)));
        }
        if self.facts.opened.is_some() {
            return match &self.sheet_view {
                Some(view) => {
                    if how != Scrolled::Over {
                        view.zoom(by.y / PRECISE_PER_NOTCH);
                    }
                    Took::By(Surface::Picture)
                }
                None => Took::Dropped(Dropped::PictureShown),
            };
        }
        let Some(surface) = list_surface(sheet).filter(|s| *s != Surface::Tools || panels::max_scroll(sheet, &self.facts) > 0.0) else {
            self.scroller.forget();
            return Took::Dropped(Dropped::PageDoesNotScroll);
        };
        self.scroller.on(surface);
        // The button pressed on the list has it: the trackpad's fingers (a thumb resting on a MacBook's while its button is pressed says MayBegin, and Cancelled when it
        // lifts) neither hold it, nor stop its throw, nor take it back afterwards.
        let span = Span { max: panels::max_scroll(sheet, &self.facts), length: panels::list_length(sheet, &self.facts), elastic: self.elastic };
        let (to, throw) = match self.scroller.event(self.facts.gallery_scroll, -by.y, how, span, self.drag.is_some(), now) {
            Moved::Nothing if self.drag.is_some() => return Took::Dropped(Dropped::ButtonHolds),
            Moved::Nothing => return Took::By(surface),
            Moved::To(to) => (to, 0.0),
            Moved::Bounce(to, speed) => (to, speed),
        };
        self.throw = throw;
        self.gallery_to = to.clamp(0.0, span.max);
        if to != self.facts.gallery_scroll {
            self.facts.gallery_scroll = to;
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        Took::By(surface)
    }

    /// A trackpad's end (its fingers lifted, or its momentum's end) read in a turn the mouse was not ours: handed on with nothing in it all the same, so that a list past its
    /// end is let go whatever window the gesture's last events went to. What took it, or why nothing did (anything but an end: the mouse was not ours).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn scroll_ended_away(&mut self, how: Scrolled, now: Instant) -> Took {
        if !matches!(how, Scrolled::Lifted | Scrolled::Over) {
            return Took::Dropped(Dropped::MouseNotOurs);
        }
        if self.facts.sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.scroll_ended_away();
            }
        } else {
            self.scroller.ended_away();
        }
        self.scroll_precise(Vec2::ZERO, how, now)
    }

    /// How many pixels of the game's picture one of the page's own units is: the page is [`layout::WIDTH`] of them across its place (704 of the menu's units), what a
    /// trackpad's points are turned into for its list to go one to one with the fingers. (The menu's unit, [`Placed::unit`], took a list 0.69 of the way.)
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn page_unit(&self) -> Option<f32> {
        self.takeover_place.map(|p| p.rect.width() / layout::WIDTH as f32)
    }

    /// The button holds a list of the page: it follows the pointer wherever it goes, off its page and over the other parts too, until let go ([`desk_shared::hit`]).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub fn holds_list(&self) -> bool {
        self.drag.is_some()
    }

    /// The sheet's list (Worlds' own on Worlds) stretched `past` its start by fingers that hold it still and are heard of no more, as a test forces it: the trackpad
    /// still says it holds the list, nothing is thrown, nothing of the page is to paint; only the last guard can let it go.
    #[cfg(test)]
    pub fn held_stretched_for_test(&mut self, past: f32, now: Instant) {
        match (self.facts.sheet, self.stage.worlds.as_mut()) {
            (Some(Sheet::Worlds), Some(worlds)) => worlds.held_stretched_for_test(past, now),
            (Some(sheet), _) => {
                self.scroller.on(list_surface(sheet).expect("a list"));
                self.trackpad_sheet = self.facts.sheet;
                (self.facts.gallery_scroll, self.gallery_to, self.throw) = (-past, 0.0, 0.0);
                self.scroller.held_unheard_for_test(-past, now);
            }
            _ => panic!("no page"),
        }
    }

    /// The button holds a list, the sheet's or Worlds' own (a press on it that may be a drag): let go only by the button, so a button let go off our windows lets go of it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn button_holds_a_list(&self) -> bool {
        self.drag.is_some() || (self.facts.sheet == Some(Sheet::Worlds) && self.stage.worlds.as_ref().is_some_and(|w| w.holds_list()))
    }

    /// A list moves by itself or under a trackpad's fingers (a trackpad's scroll and its momentum, a throw, a wheel glide,
    /// a drag, or a bounce at its end): its page is drawn at each of the display's frames.
    pub fn gliding(&self) -> bool {
        let past = self.facts.sheet.is_some_and(|sheet| {
            let x = self.facts.gallery_scroll;
            x < 0.0 || x > panels::max_scroll(sheet, &self.facts)
        });
        let wheel_glide = self.facts.sheet.is_some() && (self.gallery_to - self.facts.gallery_scroll).abs() >= 0.5;
        self.scroller.holds()
            || self.throw != 0.0
            || self.drag.is_some()
            || wheel_glide
            || past
            || (self.facts.sheet == Some(Sheet::Worlds) && self.stage.worlds.as_ref().is_some_and(|w| w.gliding()))
    }

    /// True while any sheet list, tab pill slide, or panel appear spring is actively animating (drives adaptive display-rate pacing).
    pub fn animating(&self) -> bool {
        self.gliding()
            || self.wheel_bounce != 0.0
            || self.facts.tab_slide.is_some()
            || self.closing_page.as_ref().is_some_and(|page| page.moving())
            || self.list.iter().chain(self.takeover.iter()).any(|p| p.shown && !p.appear.settled())
    }

    /// A 3D picture waits for VRChat's camera.
    pub fn picture_waiting(&self) -> bool {
        self.facts.picture_wait.is_some()
    }

    /// The gallery's page paints again.
    pub(super) fn gallery_dirty(&mut self) {
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
            panel.hover = None;
        }
        for panel in &mut self.list {
            panel.dirty = true;
        }
    }

    /// VR: the panel on the sheet relays to the overlay's own 3D worlds, whose view `status` says what it does. What it asked since last time.
    pub(in crate::overlay) fn world_relay(&mut self, status: crate::overlay::worlds::panel::Status) -> Vec<crate::overlay::worlds::Relayed> {
        let showing = status.current.is_some();
        // Asked from the gallery, which has no page of the view's own to say it on.
        let said = match (&status.error, &status.stage) {
            (Some(why), _) => Some((tr("It cannot show in 3D").to_string(), why.clone())),
            (None, Some(stage)) => Some((tr("Getting it ready").to_string(), stage.clone())),
            (None, None) => None,
        };
        // What the view says goes to the page first: the back's hole is the page's, as of this status, or it came a turn after the page's.
        let mut asked = self.stage.worlds.as_mut().map_or_else(Vec::new, |worlds| worlds.relay_to(status.clone()));
        // The sheet's back has the same hole as the page on it: page units to its own, the page lying 52 under its top.
        let hole = self.stage.worlds.as_ref().filter(|_| self.facts.sheet == Some(Sheet::Worlds)).and_then(|w| w.small_hole());
        let hole = hole.map(|h| egui::Rect::from_min_max(pos2(h.min.x * 0.6875, h.min.y * 0.6875 + panels::SHEET_HEAD), pos2(h.max.x * 0.6875, h.max.y * 0.6875 + panels::SHEET_HEAD)));
        if showing != self.facts.view_showing || said != self.facts.view_said || status.small != self.facts.view_small || hole != self.facts.sheet_hole || status.current_local != self.facts.view_dir {
            self.facts.view_showing = showing;
            self.facts.view_dir = status.current_local.clone();
            self.facts.view_said = said;
            self.facts.view_small = status.small;
            self.facts.sheet_hole = hole;
            for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                panel.dirty = true;
            }
        }
        asked.append(&mut self.local_asked);
        let left = self.small_here_left(&status, &asked);
        asked.extend(left);
        asked
    }

    /// What shows "Small here" in its world's page goes with the page (batch 1213, Enzo: "going back to the list of world or elsewhere, the 3D capture appears
    /// behind the menu instead of just turning off"). Shown small and lying in the page's hole, it is remembered; when that world's page is no longer up (the list,
    /// another world, another sheet, the menu closed) and it is still small, in nobody's hand, it is hidden. Taken in a hand, set to stand in the room, or shown
    /// around the person, it is theirs and stays. Hidden, it does not come back by itself when that world is opened again.
    ///
    /// CT4 (review of the camera and overlay tools, batch 1214): it is the page's from the press of Small here, not only once it lies docked. Asked on an uncached
    /// world, it downloads first with nothing docked; Back to the list then left nothing to hide, and the download, done, stood it small behind the menu.
    pub(super) fn small_here_left(&mut self, status: &crate::overlay::worlds::panel::Status, asked: &[crate::overlay::worlds::Relayed]) -> Option<crate::overlay::worlds::Relayed> {
        use crate::overlay::worlds::{panel::Action as ViewAction, Relayed};
        /// How long a request may go unseen in the view's status (it is relayed to the view and taken at its next turn).
        const TAKEN_WITHIN: Duration = Duration::from_secs(2);
        let on_sheet = self.open.is_some() && self.facts.sheet == Some(Sheet::Worlds);
        let worlds = self.stage.worlds.as_ref();
        let in_hand = status.small_taken || status.small_held;
        // Small here pressed now on a world's page: the capture shown with it (asked with it, else the one current) is that page's at once.
        if on_sheet && asked.iter().any(|a| matches!(a, Relayed::View(ViewAction::Small(true)))) {
            let id = asked.iter().find_map(|a| if let Relayed::Show(entry) = a { Some(entry.id) } else { None }).or(status.current);
            if id.is_some() {
                self.small_here = id;
                self.small_here_asked = Some(Instant::now());
                // This turn's status still describes the previous capture.
                return None;
            }
        }
        if asked.iter().any(|a| matches!(a, Relayed::View(ViewAction::Small(false) | ViewAction::Hide))) {
            self.small_here = None;
            self.small_here_asked = None;
            return None;
        }
        if self.small_here_asked.is_none() && status.small && status.small_docked && !in_hand && on_sheet && worlds.is_some_and(|w| w.small_place_on_panel().is_some()) {
            self.small_here = status.current;
            self.small_here_asked = None;
            return None;
        }
        let id = self.small_here?;
        if let Some(since) = self.small_here_asked {
            if status.current == Some(id) && status.small {
                // The view took it (downloading, or shown): followed as one lying there.
                self.small_here_asked = None;
            } else if since.elapsed() < TAKEN_WITHIN {
                // Not taken yet: nothing is judged on a status from before the request (it would hide what showed before it).
                return None;
            } else {
                self.small_here = None;
                self.small_here_asked = None;
                return None;
            }
        }
        if status.current != Some(id) || !status.small || in_hand {
            self.small_here = None;
            return None;
        }
        if on_sheet && worlds.is_some_and(|w| w.on_world(id)) {
            // The page can lose its opening for a frame. Only a real grab transfers ownership.
            return None;
        }
        self.small_here = None;
        Some(Relayed::View(ViewAction::Hide))
    }

    /// What is submitted at the hole a capture shows through, read back: how solid the sheet's page and its back are at its middle and just outside it. Both must be 0 at its middle.
    pub(super) fn hole_alphas(&self) -> [Option<u8>; 4] {
        let sample = |panel: Option<&Panel>, at: Pos2| -> Option<u8> {
            let panel = panel?;
            let zoom = panel.px[0] as f32 / panel.logical.x;
            let (x, y) = ((at.x * zoom) as usize, (at.y * zoom) as usize);
            panel.pixels().get((y * panel.px[0] as usize + x) * 4 + 3).copied()
        };
        let page = self.takeover.as_ref();
        let back = self.list.iter().find(|p| p.zone == Zone::SheetBack);
        let hole = self.stage.worlds.as_ref().and_then(|w| w.small_hole());
        let back_hole = self.facts.sheet_hole;
        [
            hole.and_then(|h| sample(page, h.center())),
            hole.and_then(|h| sample(page, pos2(h.center().x, h.max.y + 8.0))),
            back_hole.and_then(|h| sample(back, h.center())),
            back_hole.and_then(|h| sample(back, pos2(h.center().x, h.max.y + 8.0))),
        ]
    }

    /// How solid the sheet's page and its back are across their holes, on a grid just inside each edge: all of a hole must be clear, not only its middle.
    #[cfg(test)]
    pub(super) fn hole_alphas_across(&self) -> (Vec<Option<u8>>, Vec<Option<u8>>) {
        let sample = |panel: Option<&Panel>, at: Pos2| -> Option<u8> {
            let panel = panel?;
            let zoom = panel.px[0] as f32 / panel.logical.x;
            panel.pixels().get(((at.y * zoom) as usize * panel.px[0] as usize + (at.x * zoom) as usize) * 4 + 3).copied()
        };
        let grid = |hole: egui::Rect| -> Vec<Pos2> {
            let inner = hole.shrink(10.0);
            (0..5).flat_map(|i| (0..3).map(move |j| pos2(inner.left() + inner.width() * i as f32 / 4.0, inner.top() + inner.height() * j as f32 / 2.0))).collect()
        };
        let page = self.takeover.as_ref();
        let back = self.list.iter().find(|p| p.zone == Zone::SheetBack);
        let on_page = self.stage.worlds.as_ref().and_then(|w| w.small_hole()).map_or_else(Vec::new, |h| grid(h).into_iter().map(|at| sample(page, at)).collect());
        let on_back = self.facts.sheet_hole.map_or_else(Vec::new, |h| grid(h).into_iter().map(|at| sample(back, at)).collect());
        (on_page, on_back)
    }

    pub(in crate::overlay) fn hole_report(&self) -> String {
        let [page_middle, page_outside, back_middle, back_outside] = self.hole_alphas();
        let hole = self.stage.worlds.as_ref().and_then(|w| w.small_hole());
        format!("page hole {hole:?} alpha at its middle {page_middle:?} outside {page_outside:?}; back hole {:?} alpha at its middle {back_middle:?} outside {back_outside:?}; sheet {:?}", self.facts.sheet_hole, self.facts.sheet) // i18n: not shown (a log's line)
    }

    /// The stick's up and down, -1 to 1, for `seconds`: what is on the sheet scrolls, as a wheel does but as long as it is held. Enzo: "the up down joystick (same as the one for zoom in small 3D view) allow to scroll in scrollable pages".
    pub fn stick(&mut self, up: f32, seconds: f32, snap: &Snapshot) {
        const REST: f32 = 0.25;
        const UNITS_PER_S: f32 = 900.0;
        if up.abs() < REST {
            self.stick_paged = None;
            return;
        }
        let pace = (up.abs() - REST) / (1.0 - REST) * up.signum();
        // The page over the camera, while the laser is on it: pushed up, what is lower comes into view.
        if let Some(web) = self.web.as_mut().filter(|w| w.pointed()) {
            web.scroll(-pace * 1400.0 * seconds);
            return;
        }
        match self.facts.sheet {
            Some(Sheet::Worlds) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.scroll_by(-pace * UNITS_PER_S * seconds);
                }
            }
            Some(Sheet::Launcher | Sheet::Arrange) => {
                if let Some(page) = self.launcher.as_mut() {
                    page.scroll(pace * UNITS_PER_S * seconds);
                }
            }
            // N4N0's pages turn by whole pages, as they do on the avatar's screen.
            Some(Sheet::Menu) => {
                if self.stick_paged.is_none_or(|at| at.elapsed() >= STICK_PAGES_EVERY) && pace.abs() > 0.5 {
                    self.stick_paged = Some(Instant::now());
                    let host = &mut self.stage.host;
                    let target = if up > 0.0 { Target::Previous } else { Target::Next };
                    if !layout::target_state(&host.menu, target).hidden {
                        let effects = host.press(target);
                        host.effects(effects, snap, &self.backend);
                        host.dirty = true;
                    }
                }
            }
            Some(sheet) if self.facts.opened.is_none() => {
                let max = panels::max_scroll(sheet, &self.facts);
                self.throw = 0.0;
                self.gallery_to = (self.gallery_to - pace * UNITS_PER_S * seconds).clamp(0.0, max);
                self.facts.gallery_scroll = self.gallery_to;
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
            _ => {}
        }
    }

    /// Where on the sheet's page a capture standing small may lie.
    pub(in crate::overlay) fn small_place_on_sheet(&self) -> Option<egui::Rect> {
        self.stage.worlds.as_ref().filter(|_| self.facts.sheet == Some(Sheet::Worlds)).and_then(|w| w.small_place_on_panel())
    }

    /// Where a pointer on wheel cell `cell` (clockwise from the top) would be: its panel and a point in it, for [`Panels::hover`].
    pub fn cell_point(&self, cell: usize) -> Option<(usize, egui::Pos2)> {
        const CELLS: [Zone; 6] = [Zone::WheelWorlds, Zone::WheelYouTube, Zone::WheelPlaying, Zone::WheelAll, Zone::WheelInstances, Zone::WheelPictures];
        let zone = *CELLS.get(cell)?;
        self.all().enumerate().find(|(_, p)| p.zone == zone && p.shown).and_then(|(i, p)| p.items.first().map(|item| (i, item.rect.center())))
    }

    /// A second ring is out past a cell of the wheel's.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn second_ring(&self) -> bool {
        self.facts.bloomed.is_some()
    }

    /// A number key on the wheel: as a press on that cell, clockwise from the top.
    pub fn press_cell(&mut self, cell: usize, snap: &Snapshot) -> Pressed {
        const CELLS: [Zone; 8] = [Zone::WheelWorlds, Zone::WheelYouTube, Zone::WheelPlaying, Zone::WheelAll, Zone::WheelInstances, Zone::WheelPictures, Zone::BloomPeople, Zone::BloomWorld];
        let Some(zone) = CELLS.get(cell) else { return Pressed::default() };
        // The second ring's keys while it is out, and only then.
        if !self.list.iter().any(|p| p.zone == *zone && p.shown) {
            return Pressed::default();
        }
        for panel in self.list.iter_mut() {
            panel.hover = (panel.zone == *zone).then_some(0);
        }
        let pressed = self.press(snap);
        self.release();
        pressed
    }

    /// What to say with no menu up, in the pill over the game.
    pub fn away_words(&self, snap: &Snapshot) -> Option<(String, String)> {
        away_words(snap, &self.facts.note, self.facts.picture_mode)
    }

    /// The share row is up beside VRChat's camera in a headset: the caption goes under it ([`zones::caption_under_share`]).
    pub(in crate::overlay) fn share_row_up(&self) -> Option<f32> {
        self.needed(Zone::CameraShare).then(|| self.facts.camera.share.as_ref().map_or(0.0, panels::share_sheet::row_height))
    }

    /// Whether a part that shows only while it has something to do has it now ([`Zone::only_while_needed`]).
    pub(super) fn needed(&self, zone: Zone) -> bool {
        panels::needed(zone, &self.facts)
    }

    /// What the parts beside VRChat's camera show, besides its tiles.
    pub(super) fn camera_now(&self, snap: &Snapshot) -> panels::CameraNow {
        use crate::controller::camera_tools::{Demo, Qr};
        let tools = &snap.camera_tools;
        let qr = match &tools.qr {
            Qr::Looking => panels::CameraQr::Looking,
            Qr::NoStream => panels::CameraQr::NoPicture(orbiters_i18n::tr(&orbiters_n4n0_core::qr::no_camera_note(snap.camera_open_said)).to_string()),
            Qr::Error(why) => panels::CameraQr::NoPicture(orbiters_i18n::tr(why).to_string()),
            Qr::Seen(orbiters_n4n0::QrGlimpse::Cut(side)) => panels::CameraQr::Cut(*side),
            Qr::Seen(orbiters_n4n0::QrGlimpse::Unclear) => panels::CameraQr::Unclear,
            Qr::NotALink => panels::CameraQr::NotALink,
            Qr::Pictures(how) => panels::CameraQr::Pictures(*how),
            // Found: its page opens over the camera, and the scan stops.
            Qr::Off | Qr::Found { .. } => panels::CameraQr::Off,
        };
        let links = {
            use crate::controller::camera_tools::Links;
            match &tools.links {
                Links::Off => panels::CameraLinks::Off,
                Links::Downloading { done, total } => panels::CameraLinks::Downloading(if *total > 0 { (*done as f32 / *total as f32).clamp(0.0, 1.0) } else { 0.0 }),
                Links::Reading => panels::CameraLinks::Reading,
                Links::Found(found) => panels::CameraLinks::Found(found.clone()),
                Links::NoLink { lines } => panels::CameraLinks::NoLink(*lines),
                Links::NoStream => panels::CameraLinks::NoPicture(orbiters_i18n::tr(&orbiters_n4n0_core::qr::no_camera_note(snap.camera_open_said)).to_string()),
                Links::Error(why) => panels::CameraLinks::Failed(orbiters_i18n::tr(why).to_string()),
            }
        };
        // Offered only where it can be done: an avatar to put on, signed in to VRChat as the one playing, nothing being recorded (camera-core's rules).
        let can = snap.can_switch_demo_avatar();
        let demo = match &tools.demo {
            _ if tools.demo_avatar.is_none() => None,
            Demo::Busy => Some(panels::DemoSwitch::Busy),
            Demo::Done => self.demo_done.filter(|at| at.elapsed() < DEMO_DONE_SAID_FOR).map(|_| panels::DemoSwitch::Done),
            Demo::Error(why) if can => Some(panels::DemoSwitch::Failed(orbiters_i18n::tr(why).to_string())),
            Demo::Idle if can => Some(panels::DemoSwitch::Offered),
            _ => None,
        };
        let web = self.web.as_ref().map(camera_web::CameraWeb::facts);
        let share = self.share.view(snap);
        let preferred = snap.video_rec.source.as_deref().unwrap_or(&snap.settings.spout_sender);
        let sender = orbiters_core::video::camera_sender(snap.sources.iter().map(|s| s.name.as_str()), preferred);
        let aspect = snap.sources.iter().find(|s| Some(s.name.as_str()) == sender && s.width > 0 && s.height > 0)
            .map(|s| s.width as f32 / s.height as f32).unwrap_or(16.0 / 9.0);
        panels::CameraNow {
            finding: self.camera_finding,
            kit: snap.worn_kit,
            demo,
            qr,
            links,
            qr_by_pictures: if matches!(tools.qr, Qr::Off | Qr::Found { .. }) { crate::controller::camera_tools::by_pictures(snap) } else { tools.qr_pictures },
            picture: tools.picture,
            web,
            on_the_right: self.camera_right,
            share,
            line_up: self.camera_line_up,
            line_up_result: self.line_up_result,
            reposition: self.camera_reposition,
            dragging: self.camera_dragging,
            tools_on: self.camera_tools_on(snap),
            more: self.camera_more,
            engine_video: snap.video_recording() && orbiters_core::here::camera_frames(),
            video_session: snap.video_rec.session,
            video_state: snap.video_rec.state,
            video_first_person: snap.video_rec.first_person,
            video_seconds: snap.video_rec.seconds,
            mic: snap.video_rec.microphone(snap.settings.video.microphone),
            video_window_mode: snap.video_rec.window_mode,
            video_switched_stream: snap.video_rec.switched_stream,
            video_audio_fallback: snap.video_rec.no_game_sound,
            framing: if snap.video_rec.state == crate::state::VideoRecState::Idle { snap.settings.video.framing } else { snap.video_rec.guide },
            crop_to_guide: snap.settings.video.crop_to_guide,
            framing_open: self.camera_framing_open,
            aspect,
            osc_off: panels::osc_off_of(snap),
            place_unknown: snap.camera_place_unknown,
        }
    }

    /// A code's page in the computer's own browser, off this thread (the shell may take a moment). Tests count it rather than open anything.
    pub(super) fn open_in_browser(&mut self, url: &str) {
        #[cfg(test)]
        {
            self.opened_in_browser.push(url.to_string());
        }
        #[cfg(not(test))]
        {
            let url = url.to_string();
            std::thread::Builder::new().name("orbit-open-link".into()).spawn(move || {
                if let Err(e) = crate::controller::open_url(&url) {
                    log_warn!("orbit: the code's page did not open: {e}", e = e); // i18n: not shown (a log's line)
                }
            }).or_log("a thread could not be started");
        }
    }

    /// A code's page, in an engine started ahead when there is one.
    pub(super) fn open_web(&mut self, url: &str) {
        self.close_web();
        let remembered = self.web_remembered.iter().find(|(link, _, at)| link == url && at.elapsed() < camera_web::REMEMBERED_FOR).map(|(_, picture, _)| picture.clone());
        let spare = self.web_spare.take();
        // Used, not failed: the next scan may start another at once.
        if spare.is_some() {
            self.web_spare_at = None;
        }
        self.web = Some(camera_web::CameraWeb::open_with(url, spare, remembered));
    }

    /// The page of a code marked in the headset's view ([`crate::overlay::codes`]), whose mark was pressed: the same page as a code's read beside the
    /// camera, over it while it is up, else on a stand of its own ([`super::vr`]). It is not the camera's: it stays when that closes.
    pub(in crate::overlay) fn open_from_view(&mut self, url: &str) {
        if !self.web.as_ref().is_some_and(|web| web.asked == url && !web.failed()) {
            self.open_web(url);
        }
        self.web_from_view = true;
        self.web_ahead = None;
        // Now, not at the next `follow`: none comes while nothing of ours shows.
        self.facts.camera.web = self.web.as_ref().map(camera_web::CameraWeb::facts);
        self.camera_dirty();
    }

    /// A page opened from the view is up.
    pub(in crate::overlay) fn page_from_view(&self) -> bool {
        self.web.is_some() && self.web_from_view
    }

    /// It goes with what it stood on.
    pub(in crate::overlay) fn close_page_from_view(&mut self) {
        if self.page_from_view() {
            self.close_web();
            self.facts.camera.web = None;
            self.camera_dirty();
        }
    }

    /// Each turn: a laser is on a code's mark in the view, whose page may be next. An engine is started ahead for it (its start is what takes long),
    /// and let go of when no press came.
    pub(in crate::overlay) fn page_ahead(&mut self, pointed: bool, snap: &Snapshot) {
        if pointed {
            self.web_ahead = Some(Instant::now());
        }
        if self.web_ahead.is_some() {
            if self.web_ahead.is_some_and(|at| at.elapsed() >= AHEAD_FOR) {
                self.web_ahead = None;
            }
            self.keep_spare_web(snap);
        }
    }

    /// The page over the camera goes: its last picture is remembered a while for the same code read again ([`camera_web::REMEMBERED_FOR`]).
    pub(super) fn close_web(&mut self) {
        self.web_from_view = false;
        self.camera_framing_open = false;
        if let Some((link, picture)) = self.web.take().and_then(|web| web.last_picture()) {
            self.web_remembered.retain(|(l, _, at)| *l != link && at.elapsed() < camera_web::REMEMBERED_FOR);
            self.web_remembered.push((link, picture, Instant::now()));
            // A few pages' pictures at most (3 MB each).
            if self.web_remembered.len() > 3 {
                self.web_remembered.remove(0);
            }
        }
    }

    /// While the camera looks for a code in a headset, an engine waits for its link (Request 18); it goes when the camera stops looking (an idle browser
    /// is not kept for nothing). One that failed is started again at most every [`camera_web::SPARE_AGAIN_AFTER`].
    pub(super) fn keep_spare_web(&mut self, snap: &Snapshot) {
        use crate::controller::camera_tools::Qr;
        let looking = !self.facts.desktop && snap.camera_open_said == Some(true) && matches!(snap.camera_tools.qr, Qr::Looking | Qr::Seen(_) | Qr::NotALink | Qr::Pictures(_));
        if !looking && self.web_ahead.is_none() {
            self.web_spare = None;
            return;
        }
        if self.web_spare.as_mut().is_some_and(camera_web::Spare::failed) {
            self.web_spare = None;
        }
        if self.web_spare.is_none() && self.web_spare_at.is_none_or(|at| at.elapsed() >= camera_web::SPARE_AGAIN_AFTER) {
            self.web_spare_at = Some(Instant::now());
            self.web_spare = camera_web::Spare::start();
        }
    }

    /// Tracking state is part of the painted caption, independently of Facts.
    pub(super) fn camera_tracking(&mut self,right:bool,finding:bool) {
        if (self.camera_right,self.camera_finding)!=(right,finding) {
            self.camera_right=right;self.camera_finding=finding;self.camera_dirty();
        }
    }

    /// Lining the camera's tools up by hand while they show ([`crate::overlay::vr`]): a small round button, the same whether where they are was
    /// measured or is a guess (never offered in full by itself: owner, 2026-12-19). Under way, it stays until Done or Reset.
    pub(in crate::overlay) fn camera_line_up_state(&mut self, shown: bool) {
        let next = match self.camera_line_up {
            panels::LineUp::On => panels::LineUp::On,
            _ if !shown => panels::LineUp::Hidden,
            _ => panels::LineUp::Again,
        };
        if next != self.camera_line_up {
            self.camera_line_up = next;
            self.camera_dirty();
        }
    }

    /// Lining up as it stands ([`panels::LineUp`]).
    pub(in crate::overlay) fn camera_line_up_now(&self) -> panels::LineUp {
        self.camera_line_up
    }

    /// Reposition offered (`Some`, with what it shows) or not, as [`crate::overlay::vr`] has it this turn.
    pub(in crate::overlay) fn camera_reposition_state(&mut self, shown: Option<camera_reposition::Shown>) {
        if shown != self.camera_reposition {
            self.camera_reposition = shown;
            self.camera_dirty();
        }
        if shown.is_none() {
            self.reposition_asked = false;
        }
    }

    /// A hand holds the camera's tools ("Grab to drag"), or let them go.
    pub(in crate::overlay) fn camera_dragging_state(&mut self, dragging: bool) {
        if dragging != self.camera_dragging {
            self.camera_dragging = dragging;
            self.camera_dirty();
        }
    }

    /// Reposition was pressed since this was last asked.
    /// A QR code's page is open over VRChat's camera.
    pub(in crate::overlay) fn camera_page_up(&self) -> bool {
        self.web.is_some()
    }

    pub(in crate::overlay) fn take_camera_dismissal(&mut self) -> bool {
        std::mem::take(&mut self.dismiss_camera)
    }

    pub(in crate::overlay) fn take_reposition(&mut self) -> bool {
        std::mem::take(&mut self.reposition_asked)
    }

    /// Lining up is under way.
    pub(in crate::overlay) fn lining_up(&self) -> bool {
        self.camera_line_up == panels::LineUp::On
    }

    /// Lining up is under way, or what its Done did is still said: the caption stands where lining up put it (`zones::caption_over_cluster`),
    /// so that the eye finds the answer where it read what to do.
    pub(in crate::overlay) fn line_up_words_shown(&self) -> bool {
        self.lining_up() || self.line_up_result.is_some_and(|result| self.facts.note.as_ref() == Some(&panels::line_up_words(result)))
    }

    /// Done was pressed since this was last asked.
    /// Where the camera's tools float in a headset: as just chosen with their buttons, until the settings say it back (batch 1206).
    pub(in crate::overlay) fn camera_tools_on(&self, snap: &Snapshot) -> orbiters_core::settings::CameraToolsOn {
        self.camera_tools_held.filter(|(_, at)| at.elapsed() < LENGTH_HELD_FOR).map_or(snap.settings.orbit.camera_tools_on, |(on, _)| on)
    }

    /// Whether the camera's tools are among the parts up: around VRChat's camera alone, or beside its Quick Menu (batch 1206).
    pub(in crate::overlay) fn camera_tools_up(&self) -> bool {
        self.list.iter().any(|p| Zone::CAMERA.contains(&p.zone))
    }

    pub(in crate::overlay) fn take_line_up_done(&mut self) -> bool {
        std::mem::take(&mut self.line_up_done)
    }

    /// Reset was pressed since this was last asked.
    pub(in crate::overlay) fn take_line_up_reset(&mut self) -> bool {
        std::mem::take(&mut self.line_up_reset)
    }

    /// The window's Settings asked for a lining up: it begins where the camera's tools show.
    pub(in crate::overlay) fn start_line_up(&mut self) {
        if self.camera_line_up != panels::LineUp::On {
            self.line_up_result = None;
            self.camera_line_up = panels::LineUp::On;
            self.camera_dirty();
        }
    }

    /// A Done of a lining up, said over the camera for [`NOTE_FOR`] (batch 1207): what became of the place ([`panels::line_up_words`]).
    pub(in crate::overlay) fn line_up_said(&mut self, result: panels::LineUpResult) {
        self.line_up_result = Some(result);
        self.facts.note = Some(panels::line_up_words(result));
        self.note.until = Some(Instant::now() + NOTE_FOR);
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
        self.camera_dirty();
    }

    /// VRChat's camera closed: lining up ends, and nothing of it is kept.
    pub(in crate::overlay) fn end_line_up(&mut self) {
        self.line_up_result = None;
        self.line_up_done = false;
        self.line_up_reset = false;
        self.camera_line_up_state(false);
        if self.camera_line_up == panels::LineUp::On {
            self.camera_line_up = panels::LineUp::Hidden;
            self.camera_dirty();
        }
    }

    /// The camera's parts are painted again: what they show changed.
    pub(super) fn camera_dirty(&mut self) {
        for panel in self.list.iter_mut().filter(|p| Zone::CAMERA.contains(&p.zone)) {
            panel.dirty = true;
        }
    }

    pub(super) fn share_here_dirty(&mut self) {
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::QmShare) {
            panel.dirty = true;
        }
    }

    /// "Share 3D capture": its question goes with its capture; its capture's thumbnail read (off this thread) when another
    /// capture is offered, and painted again when it comes.
    pub(super) fn follow_share_here(&mut self, snap: &Snapshot) {
        let key = snap.explorer.share_here.as_ref().map(|h| h.key.clone());
        if self.share_asking.is_some() && key.as_deref().map(crate::controller::explorer::offer_id) != self.share_asking {
            self.share_asking = None;
        }
        if self.share_thumb.as_ref().map(|t| &t.0) != key.as_ref() {
            self.share_thumb = key.clone().map(|k| (k, None));
            self.share_thumb_coming = key.map(|key| {
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new().name("share-here-picture".into()).spawn(move || {
                    let picture = orbiters_core::bundle::read_thumbnail(std::path::Path::new(&key))
                        .map(|(w, h, rgba)| ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba));
                    let _ = tx.send((key, picture));
                }).or_log("a thread could not be started");
                rx
            });
            self.share_here_dirty();
        }
        if let Some(Ok((key, picture))) = self.share_thumb_coming.as_ref().map(|rx| rx.try_recv()) {
            self.share_thumb_coming = None;
            if let Some(thumb) = self.share_thumb.as_mut().filter(|t| t.0 == key) {
                thumb.1 = picture.map(std::sync::Arc::new);
                self.share_here_dirty();
            }
        }
    }

}
